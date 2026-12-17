//! zd1: the Zeppelin Air from a terminal, over USB or the network (`--net`). Every flow is host/core's (the web page
//! runs the same ones); this is the command line around them. Real USB, or the emulator's bridge with
//! `ZD1DFU_EMU=host:port`.

mod dfu;
mod files;
mod fmt;
mod http;
mod net;
mod term;

use clap::builder::{PossibleValuesParser, TypedValueParser};
use clap::{Parser, Subcommand, ValueEnum};
use files::{read, repo, write};
use futures_lite::future::block_on;
use std::path::PathBuf;
use std::rc::Rc;
use term::Term;
use zd1_host::image::McuImage;
use zd1_host::spec::{BootOp, HoldFor, Key, ModOp, Slot, SpecEnum};
use zd1_host::usb::{Bus, EmuBus, NusbBus};
use zd1_host::{
    Confirm, Error, Events, Link, Mcu, Result, bl2web, console, flash, install, lab, msg, on, plan, settings, speaker,
    update, upgrade, xmodem,
};

#[derive(Parser)]
#[command(
    name = "zd1",
    version,
    about = "The Zeppelin Air over USB or the network: our MCU firmware's host link (docs/protocol/host.md, \
    docs/protocol/net.md), the module OS's settings, updates of both boards, the DFU bootloader. With \
    ZD1DFU_EMU=host:port, the emulator's.",
    after_help = "Exit status: 0 done; 1 failed (the MCU refused, a flow's verdict); 69 the speaker isn't on USB or \
    left it; 77 the gate is locked or nobody pressed ON/OFF; 124 no answer in time; 130 stopped (Ctrl-C)."
)]
struct Cli {
    /// Wait this long (s) for the speaker to come on USB.
    #[arg(long, global = true, default_value_t = 0.0)]
    wait: f64,
    /// Print the MCU's log as the command reads it (the module's console among it). Every command's polls drain the
    /// log: without this, those that don't report in it (`update`, `info`, ...) drop what they read.
    #[arg(long, global = true)]
    log: bool,
    /// The speaker over the network, at HOST (its address or NAME.local; HOST:PORT): through our module OS, a client
    /// paired the first time by holding ON/OFF on the speaker for 5 s (docs/protocol/net.md). What changes the boards'
    /// firmware other than the system update stays USB's.
    #[arg(long, global = true, value_name = "HOST")]
    net: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// The speaker at a glance: the MCU, the source and amp, the network module, the gate.
    Info,
    /// The firmware's internals: protections (temperature), audio path, USB audio, the module's link, the remote.
    Diag,
    /// The firmware's version (answered from the interrupt: works while the MCU is busy).
    Hello,
    /// What image files are, as JSON lines (kind, version, size, SHA-256): MCU firmware, a backup, a system image, a .bcd. The
    /// release manifest the web page reads is made of these (tools/zeppelin/web.py, docs/web.md).
    Image { files: Vec<PathBuf> },
    /// The MCU's log since it was last read (the module's console among it).
    Log {
        /// Keep following (Ctrl-C ends).
        #[arg(short, long)]
        follow: bool,
    },
    /// Play a source; a receiver of the module OS needs a sender connected.
    Play {
        #[arg(value_parser = PossibleValuesParser::new(speaker::PLAY))]
        what: String,
    },
    /// Standby.
    Standby,
    /// The volume, 0 (mute) .. 71; and the bass, -3 .. +1 as stock's menu had it (0, the default: away from walls;
    /// -1: back to a wall; -2: a corner).
    Volume {
        step: Option<u8>,
        #[arg(long, allow_negative_numbers = true, value_parser = clap::value_parser!(i8).range(-3..=1))]
        bass: Option<i8>,
    },
    /// A key, as if pressed on the speaker or the remote.
    Key {
        #[arg(value_parser = spec_enum::<Key>())]
        key: Key,
    },
    /// The amp: allowed until the MCU restarts, allowed from every boot (the default), or locked (also at boot).
    Amp { mode: AmpMode },
    /// The speaker's behaviour, kept in the EEPROM.
    Prefs {
        /// A USB stream that starts takes the speaker by itself.
        #[arg(long)]
        auto_switch: Option<OnOff>,
        /// A source silent this many minutes switches the amp off (1 .. 30; 5 unless set).
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..=30))]
        amp_idle: Option<u16>,
        /// The highest volume step on every source, whatever sets it (keys, remote, the computer, the network's
        /// senders), 1 .. 71 (71 unless set); a lower cap takes the volume down to it.
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=71))]
        volume_cap: Option<u8>,
    },
    /// The gate in front of requests that change the speaker: its state, or ask for a press of ON/OFF now, lock it,
    /// or open it for good (a unit tools drive unattended).
    Gate { action: Option<GateAction> },
    /// A person at the speaker allows an MCU firmware from the module (ON/OFF held 5 s within 30 s): the MCU takes the
    /// one our OS has staged once, until 60 s after the module's next ready (10 minutes at most; `zd1-ctl mcu-update`
    /// on the module; a network update asks this itself, docs/protocol/net.md).
    Allow,
    /// The module into BL2's web updater on its Ethernet (ON/OFF held 5 s within 30 s), which takes the release's file
    /// (`zd1 bl2web ADDR FILE --yes`): a Lightning model's `zd1l-V.fw` for both chips (the MCU into B&W's
    /// bootloader; a power cut, or ON/OFF held 3 s, goes back), a Zeppelin Air's `os-V.bcd` (the module alone; back by
    /// itself after 20 minutes with nothing written).
    Bl2Updater {
        /// then this file to it (`zd1 bl2web`'s steps): the release's `zd1l-V.fw` or `os-V.bcd`
        file: Option<PathBuf>,
        /// where the updater answers (default: the module's Ethernet address now; BL2 asks DHCP for itself, usually
        /// the same lease)
        #[arg(long)]
        addr: Option<String>,
        /// reach it through this network interface (`zd1 bl2web --iface`)
        #[arg(long)]
        iface: Option<String>,
    },
    /// A file to BL2's web updater at ADDR (the module in BL2: `zd1 bl2-updater`, a Lightning model's key-hold, `zd1
    /// module esc`): which BL2 answers, then with --yes the file, written once confirmed, its write followed
    /// (host/core's bl2web). The Zeppelin Air's (2010) takes a `.bcd`, the Lightning model's (2012) a B&W `.fw` for
    /// both chips. WRITES THE MODULE'S APP PARTITION (and on a Lightning model the MCU's app).
    Bl2web {
        /// HOST[:PORT] (80 by default)
        target: String,
        file: PathBuf,
        /// upload and write (else only look at what answers)
        #[arg(long)]
        yes: bool,
        /// through this network interface (a USB Ethernet dongle beside the Wi-Fi: `en8`)
        #[arg(long)]
        iface: Option<String>,
    },
    /// The module OS's settings (docs/module/settings.md): all of them, one, or one changed ("" = its default); an
    /// action's key does it (wifi.add, wifi.forget, wifi.first, airplay.forget, reset).
    Settings {
        key: Option<String>,
        value: Option<String>,
        /// The settings that differ from their defaults, as KEY=VALUE lines (what --import takes; no secrets).
        #[arg(long, conflicts_with_all = ["key", "import"])]
        export: bool,
        /// Write the settings in this file (KEY=VALUE lines, `--export`'s).
        #[arg(long, conflicts_with = "key")]
        import: Option<PathBuf>,
    },
    /// The module back to its defaults: every setting; with --all the known Wi-Fi networks and AirPlay's pairings too.
    Reset {
        #[arg(long)]
        all: bool,
        #[arg(long)]
        yes: bool,
    },
    /// The controllers paired with AirPlay (with a PIN, `zd1 settings airplay.pin 1234`), or all of them forgotten.
    Pairings {
        #[arg(long)]
        forget: bool,
    },
    /// The snapservers on the speaker's networks (mDNS), for `zd1 settings snapcast.server HOST:PORT`.
    Servers,
    /// The clients paired with the speaker over the network (`--net`), or one forgotten (its id, or all).
    Paired {
        #[arg(long, value_name = "ID")]
        forget: Option<String>,
    },
    /// A system image signed for the network update (docs/protocol/net.md): the header (its version, build date,
    /// length and SHA-256, signed with KEY), then the image.
    Sign {
        /// The system image (system.cpio.gz).
        image: PathBuf,
        /// The signing key (`zd1 keygen`).
        #[arg(long)]
        key: PathBuf,
        /// Where it goes [default: IMAGE without .cpio.gz, + .signed].
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// A new key to sign system updates with: OUT (secret: only this user reads it) and OUT.pub, the half a speaker
    /// trusts (the release key's goes into the image, module/os/rootfs/etc/zd1/keys; a developer's onto one speaker,
    /// /data/zd1/keys).
    Keygen { out: PathBuf },
    /// The module OS's State record: every field (its settings and its status; docs/module/settings.md).
    State,
    /// Our firmware on both boards, from any state: the module's boot image through the bootloader's relay, the MCU
    /// firmware (a backup first), the module's first boot, the system. A stock speaker: hold ON/OFF while plugging it
    /// in (DFU). Defaults: this checkout's builds.
    Install {
        /// The module's boot image (os.bcd: the stub, the kernel, the rescue).
        #[arg(long)]
        bcd: Option<PathBuf>,
        /// It is on the module already (a repair: the MCU firmware and the system only).
        #[arg(long, conflicts_with = "bcd")]
        no_bcd: bool,
        /// The MCU firmware (Intel HEX or the app region's .bin).
        #[arg(long)]
        mcu: Option<PathBuf>,
        /// The system image (system.cpio.gz), with --no-bcd (a boot image's rescue is the system: it installs itself).
        #[arg(long, requires = "no_bcd")]
        system: Option<PathBuf>,
        /// Where the MCU backup goes (units/<unit>; the one unit in units/ by default).
        #[arg(long)]
        unit: Option<PathBuf>,
        #[arg(long)]
        yes: bool,
    },
    /// The stock firmware back on both boards, the module first: the stock .bcd through the relay (~6.5 min), then
    /// the stock MCU firmware (blobs/zd1/mcu/zd1-2.04.05.hex, or a backup's app_flash.bin), with a backup of what is on
    /// the MCU first. The speaker comes up unconfigured, as from the factory.
    Rollback {
        /// The stock module image (.bcd).
        bcd: PathBuf,
        /// The stock MCU firmware (.hex, or a backup's app_flash.bin).
        mcu: PathBuf,
        #[arg(long)]
        unit: Option<PathBuf>,
        #[arg(long)]
        yes: bool,
    },
    /// The speaker's name everywhere (AirPlay, Spotify Connect, Snapcast).
    Name { name: Option<String> },
    /// The Wi-Fi: how it is (the network, whether it is joined, the access point and signal, the address), join a
    /// network (the passphrase is asked for here and turned into the WPA2 key on this computer; only the key goes to
    /// the speaker), the networks around the speaker, or none.
    Wifi {
        ssid: Option<String>,
        /// A network without a key.
        #[arg(long, conflicts_with = "passphrase_file")]
        open: bool,
        /// The passphrase from this file's first line.
        #[arg(long)]
        passphrase_file: Option<PathBuf>,
        /// No Wi-Fi.
        #[arg(long, conflicts_with_all = ["ssid", "open", "scan"])]
        off: bool,
        /// The networks the speaker's radio sees (a scan takes a few seconds).
        #[arg(long, conflicts_with_all = ["ssid", "open"])]
        scan: bool,
        /// The networks the speaker knows, the preferred first.
        #[arg(long, conflicts_with_all = ["ssid", "open", "scan", "off"])]
        known: bool,
        /// Forget SSID.
        #[arg(long, requires = "ssid", conflicts_with_all = ["open", "passphrase_file", "first"])]
        forget: bool,
        /// Prefer SSID, a known network (put it first).
        #[arg(long, requires = "ssid", conflicts_with_all = ["open", "passphrase_file"])]
        first: bool,
    },
    /// The Wi-Fi address: dhcp, or ADDRESS/PREFIX.
    Ip {
        /// off, dhcp, or a fixed ADDRESS/PREFIX
        address: String,
        #[arg(long)]
        gateway: Option<String>,
        #[arg(long)]
        dns: Option<String>,
        /// The wired interface (default: Wi-Fi).
        #[arg(long)]
        eth: bool,
    },
    /// A receiver of the module OS on or off.
    Receiver { name: Receiver, state: OnOff },
    /// The module's system into the slot that doesn't run, then that slot started once: kept if it gets ready, else
    /// the MCU goes back (docs/module/updater.md). A .bcd: the module's boot image instead (stub, kernel, rescue),
    /// through the bootloader's relay (~5 min; a module in BL2 with no image: BL2's XModem), the module then up on
    /// its good slot.
    Update {
        /// A slot's root, gzip'd cpio, or our .bcd [default: emu/img/os/system.cpio.gz].
        image: Option<PathBuf>,
        /// Install it, don't start it (`zd1 slot try SLOT --restart` later).
        #[arg(long)]
        no_start: bool,
        /// The module console's speed while it runs.
        #[arg(long, default_value_t = 1_000_000)]
        baud: u32,
        /// A test: ABORT this many seconds into the stream (the MCU must answer, the slot holds nothing).
        #[arg(long, value_name = "S")]
        abort_after: Option<f64>,
        /// The emulator without the MCU's part: zd1-update fed over the module console's socket (ZD1_MODCON_EMU).
        #[arg(long)]
        uart: bool,
        /// `--net`: sign the image with this key first (over the network a system must be signed: `zd1 sign`).
        #[arg(long)]
        key: Option<PathBuf>,
    },
    /// The speaker brought to a release, the cheapest way from where it is (host/core's `plan` and `upgrade`; the
    /// page's Update): what is behind (the module's boot image, its system, the main board's firmware), then one
    /// route at a time, the speaker read and the rest planned again after each. Over USB or `--net`; the holds of
    /// ON/OFF a route asks need a person at the speaker. Without --yes: the plan only.
    Upgrade {
        /// A directory with a release index (index.json and its files, as the page's images/), or image files (each
        /// by what it is) [default: this checkout's builds].
        release: Vec<PathBuf>,
        /// Where an MCU backup goes (units/<unit>; the one unit in units/ by default).
        #[arg(long)]
        unit: Option<PathBuf>,
        /// Reach BL2's web updater through this network interface (`zd1 bl2web --iface`).
        #[arg(long)]
        iface: Option<String>,
        /// Where BL2's web updater answers, HOST[:PORT] (default: the module's Ethernet address; BL2 asks DHCP for
        /// itself, usually the same lease).
        #[arg(long)]
        addr: Option<String>,
        /// `--net`: sign the release's system with this key (a release without a signed one: `zd1 sign`).
        #[arg(long)]
        key: Option<PathBuf>,
        #[arg(long)]
        yes: bool,
    },
    /// Our MCU firmware onto the speaker: into DFU, a backup into UNIT/mcu/dfu-backups/, flash, verify, start, check.
    Flash {
        /// Intel HEX, or the app region's .bin [default: mcu/result/zd1.hex].
        image: Option<PathBuf>,
        /// The unit's directory [default: the one in units/].
        #[arg(long)]
        unit: Option<PathBuf>,
    },
    /// Which system slot the module starts (docs/module/storage.md).
    Slot {
        #[command(subcommand)]
        op: Option<SlotOp>,
        /// Restart the module now.
        #[arg(long, global = true)]
        restart: bool,
    },
    /// The network module's console over the host link (BL1's and BL2's menus, our OS's shell): a terminal on it
    /// (Ctrl-] leaves), shell commands, or what it says.
    Console {
        #[command(subcommand)]
        action: Option<ConsoleAction>,
    },
    /// The network module's power, and into BL2: over SPI (bl2: an image that answers it), or through BL1's serial
    /// menu (esc: whatever the image).
    Module {
        #[arg(value_parser = spec_enum::<ModOp>())]
        op: ModOp,
        /// How long to wait (s; 0: 120) for POWER and BL2.
        #[arg(short, long, default_value_t = 0)]
        timeout: u16,
    },
    /// A module register over SPI.
    Reg {
        #[command(subcommand)]
        op: RegOp,
    },
    /// The module OS's debug services (telnet shell, memory server), until the MCU powers off.
    Debug {
        #[arg(value_parser = spec_enum::<zd1_host::spec::Debug>())]
        mode: zd1_host::spec::Debug,
    },
    /// Read the MCU's memory: a hex dump, or with --out the bytes into a file (e.g. `zd1 peek 0x80000000 0x8000 --out
    /// boot.bin`: the bootloader and the stage behind it, which a B&W .dmb leaves in place).
    Peek {
        #[arg(value_parser = number::<u32>)]
        addr: u32,
        #[arg(value_parser = number::<u32>, default_value = "16")]
        len: u32,
        /// 32-bit reads (registers).
        #[arg(short, long)]
        words: bool,
        /// Write the bytes to this file instead of printing them.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Write the MCU's memory.
    Poke {
        #[arg(value_parser = number::<u32>)]
        addr: u32,
        #[arg(value_parser = hex)]
        data: Hex,
        /// 32-bit writes (registers).
        #[arg(short, long)]
        words: bool,
    },
    /// Restart the MCU's firmware (the module powered off first).
    Reboot,
    /// Into the B&W DFU bootloader (03EB:2FF8).
    Bootloader,
    /// The B&W DFU bootloader itself (`zd1 bootloader` gets there).
    Dfu {
        #[command(subcommand)]
        cmd: dfu::DfuCmd,
    },
    /// The bulk pipe into DISCARD: throughput, and the MCU's CRC-32 against ours.
    BulkTest {
        #[arg(default_value_t = 4.0)]
        mb: f64,
    },
    /// A module image through BL2's XModem over SPI, driven by our MCU. BL2 erases the app partition first.
    Xmodem {
        image: PathBuf,
        /// The module is in BL2 already.
        #[arg(long)]
        in_bl2: bool,
        /// A rehearsal: only N blocks, no EOT (leaves the app partition invalid).
        #[arg(long)]
        blocks: Option<usize>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum AmpMode {
    Allow,
    Auto,
    Deny,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum OnOff {
    On,
    Off,
}

#[derive(Clone, Copy, ValueEnum)]
enum GateAction {
    Unlock,
    Lock,
    Open,
}

#[derive(Subcommand)]
enum ConsoleAction {
    /// Commands on our OS's shell, one after the other, each to its end: their output, and the exit status of the
    /// last.
    Run {
        /// Seconds per command.
        #[arg(short, long, default_value_t = 30)]
        timeout: u32,
        #[arg(required = true)]
        cmds: Vec<String>,
    },
    /// Print what the console says (Ctrl-C ends).
    Log,
}

#[derive(Clone, Copy, ValueEnum)]
enum Receiver {
    Airplay,
    Spotify,
    Snapcast,
}

#[derive(Clone, Copy, ValueEnum)]
enum TrySlot {
    A,
    B,
    Rescue,
}

#[derive(Clone, Copy, ValueEnum)]
enum GoodSlot {
    A,
    B,
}

#[derive(Subcommand)]
enum SlotOp {
    /// Start a slot once at the module's next boot: it becomes the good one when it gets ready.
    Try { slot: TrySlot },
    /// Make a slot the good one.
    Good { slot: GoodSlot },
    /// Forget a try and the failures since the last ready.
    Clear,
    /// The boot image's system into a slot: the rescue started once installs itself into the slot that isn't the good
    /// one, then that slot started once (what `zd1 update os.bcd` ends with).
    Install,
}

#[derive(Subcommand)]
enum RegOp {
    /// F: its two bytes; with --v the variable-length payload.
    Read {
        #[arg(value_parser = number::<u8>)]
        reg: u8,
        #[arg(long)]
        v: bool,
    },
    /// F: two bytes; with --v a variable-length payload.
    Write {
        #[arg(value_parser = number::<u8>)]
        reg: u8,
        #[arg(value_parser = hex)]
        data: Hex,
        #[arg(long)]
        v: bool,
    },
}

/// A spec enum's values as choices, by their lower-case names.
fn spec_enum<E: SpecEnum + Send + Sync>() -> impl TypedValueParser<Value = E> {
    PossibleValuesParser::new(E::ALL.iter().map(|e| e.to_string())).map(|s| s.parse::<E>().expect("one of the choices"))
}

/// A number, decimal or 0x hex, that fits `T`.
pub fn number<T: TryFrom<u64>>(s: &str) -> std::result::Result<T, String> {
    let n = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u64::from_str_radix(h, 16),
        None => s.parse(),
    }
    .map_err(|e| e.to_string())?;
    T::try_from(n).map_err(|_| format!("{s}: at most {} bits", 8 * size_of::<T>()))
}

#[derive(Clone)]
struct Hex(Vec<u8>);

/// Hex digits (spaces between them allowed) as bytes.
fn hex(s: &str) -> std::result::Result<Hex, String> {
    zd1_host::text::unhex(&s.split_whitespace().collect::<String>())
        .map(Hex)
        .ok_or_else(|| "hex digits, two per byte".into())
}

/// The most bytes one Peek reads (the spec's `Data`, `Bytes[248]`; a multiple of 4 for --words).
const PEEK_MAX: u32 = 248;

fn main() {
    let cli = Cli::parse();
    let r = match (offline(&cli.cmd), &cli.net, EmuBus::from_env()) {
        (Some(r), ..) => r,
        (None, Some(addr), _) => block_on(run_net(&addr.clone(), cli)),
        (None, None, Some(b)) => block_on(run(&b, cli)),
        (None, None, None) => block_on(run(&NusbBus, cli)),
    };
    match r {
        Ok(c) => std::process::exit(c),
        Err(e) => {
            eprintln!("zd1: {e}");
            std::process::exit(exit_status(&e))
        }
    }
}

/// The exit status for an error (`zd1 --help`).
fn exit_status(e: &Error) -> i32 {
    match e.code() {
        "CANCELLED" => 130,
        "TIMEOUT" => 124,
        "GONE" | "DEVICE" => 69,
        "LOCKED" | "DENIED" => 77,
        _ => 1,
    }
}

/// The commands that need no speaker: their exit status (None: the command needs one).
fn offline(cmd: &Cmd) -> Option<Result<i32>> {
    let r = match cmd {
        Cmd::Image { files } => files.iter().try_for_each(|f| files::image_json(f).map(|j| println!("{j}"))),
        Cmd::Bl2web { target, file, yes, iface } => (|| {
            let h = http::Tcp::new(target, iface.clone())?;
            block_on(bl2web(&h, file, *yes))
        })(),
        Cmd::Sign { image, key, out } => (|| {
            let seed = signing_key(key)?;
            let signed = zd1_host::image::sign_system(&read(image)?, &seed)?;
            let out = out.clone().unwrap_or_else(|| {
                let name = image.file_name().map_or("system".into(), |n| n.to_string_lossy().into_owned());
                image.with_file_name(format!("{}.signed", name.trim_end_matches(".gz").trim_end_matches(".cpio")))
            });
            write(&out, &signed)?;
            println!("{}: {}", out.display(), files::image_json(&out)?);
            Ok(())
        })(),
        Cmd::Keygen { out } => (|| {
            let mut seed = [0u8; 32];
            std::fs::File::open("/dev/urandom")
                .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut seed))
                .map_err(|e| Error::Failed(format!("/dev/urandom: {e}")))?;
            let public = zd1_host::hex(&zd1_release::public_key(&seed));
            files::write_private(out, format!("{}\n", zd1_host::hex(&seed)).as_bytes())?;
            let pubfile = PathBuf::from(format!("{}.pub", out.display()));
            write(&pubfile, format!("# zd1 system update key {}\n{public}\n", &public[..8]).as_bytes())?;
            println!("{public}\n(the secret half in {}, the public one in {})", out.display(), pubfile.display());
            Ok(())
        })(),
        _ => return None,
    };
    Some(r.map(|_| 0))
}

/// `file` to the BL2 web updater behind `h` (`zd1 bl2web`): what answers, then with `yes` the upload and its write.
async fn bl2web(h: &http::Tcp, file: &std::path::Path, yes: bool) -> Result<()> {
    let data = read(file)?;
    let which = bl2web::look(h).await?;
    println!("{}:{}: {which:?}", h.host, h.port);
    let lightning = match which {
        bl2web::Bl2::Zd1l { .. } => true,
        bl2web::Bl2::Zd1 => false,
        _ => return Err(Error::Failed("no BL2 web updater answers there".into())),
    };
    if !yes {
        println!("dry run: --yes to upload {} ({} bytes) and write it", file.display(), data.len());
        return Ok(());
    }
    let name = file.file_name().map_or("image".into(), |n| n.to_string_lossy().into_owned());
    let t0 = zd1_host::now_ms();
    bl2web::upload(h, lightning, &data, &name).await?;
    println!("taken and confirmed ({:.0} s): the updater writes it", (zd1_host::now_ms() - t0) / 1000.0);
    bl2web::burn(h, lightning, |p| {
        let part = match p.part.as_str() {
            "1" => "the main board's part: ",
            "2" => "the module's part: ",
            _ => "",
        };
        eprintln!("  {part}{}", p.percent.map_or("?".into(), |n| format!("{n} %")));
    })
    .await?;
    println!(
        "written ({:.0} s): the speaker starts it (the Zeppelin Air's main board starts the module again as at power-up)",
        (zd1_host::now_ms() - t0) / 1000.0
    );
    Ok(())
}

/// A signing key's file (`zd1 keygen`): the seed, 64 hex digits.
fn signing_key(path: &std::path::Path) -> Result<[u8; 32]> {
    zd1_host::text::unhex_n::<32>(&String::from_utf8_lossy(&read(path)?))
        .ok_or_else(|| Error::Failed(format!("{}: not a signing key (64 hex digits)", path.display())))
}

/// The speaker over the network (`--net HOST`): what travels there (docs/protocol/net.md); the system update signed.
async fn run_net(addr: &str, cli: Cli) -> Result<i32> {
    let term = Rc::new(Term::default());
    term.show_log(cli.log);
    let ev: Rc<dyn Events> = term.clone();
    match cli.cmd {
        Cmd::Update { image, key, no_start: false, uart: false, abort_after: None, .. } => {
            let image = read(&image.unwrap_or_else(|| repo().join("emu/img/os/system.cpio.gz")))?;
            let signed = match (zd1_host::image::signed_system(&image), key) {
                (Some(_), _) => image,
                (None, Some(k)) => zd1_host::image::sign_system(&image, &signing_key(&k)?)?,
                (None, None) => {
                    return Err(Error::Failed(
                        "over the network a system must be signed: --key KEY, or `zd1 sign`".into(),
                    ));
                }
            };
            term::catch_ctrl_c(); // Ctrl-C sends ABORT
            let m = net::connect(addr, ev.clone()).await?;
            let again = async || net::connect(addr, Rc::new(zd1_host::Quiet)).await;
            Ok(match update::system_over_network(m, &signed, again).await?.0 {
                update::Outcome::FellBack { .. } => 1,
                _ => 0,
            })
        }
        Cmd::Update { .. } => {
            Err(Error::Failed("over the network: `zd1 --net HOST update [IMAGE] [--key KEY]` only".into()))
        }
        Cmd::Upgrade { release, unit, iface, addr: bl2, key, yes } => {
            let conn = upgrade::Conn::Net(net::connect(addr, ev.clone()).await?);
            let host = CliHost {
                bus: &NusbBus,
                net: Some(addr.into()),
                unit,
                iface,
                bl2,
                ev: ev.clone(),
                ..Default::default()
            };
            upgrade_cmd(host, conn, &release, key, yes).await
        }
        Cmd::Bl2Updater { file: Some(file), addr: at, iface } => {
            let conn = upgrade::Conn::Net(net::connect(addr, ev.clone()).await?);
            let host = CliHost { bus: &NusbBus, net: Some(addr.into()), iface, ev: ev.clone(), ..Default::default() };
            bl2_updater_cmd(host, conn, &file, at).await
        }
        Cmd::Dfu { .. } | Cmd::Flash { .. } | Cmd::Install { .. } | Cmd::Rollback { .. } => {
            Err(Error::Failed("the MCU's firmware and the boot image go over USB".into()))
        }
        cmd => {
            let again = cuts_off(&cmd);
            let mut m = net::connect(addr, ev.clone()).await?;
            let code = match speaker_cmd(&mut m, cmd, &ev).await? {
                Ok(code) => code,
                Err(_) => return Err(Error::Failed("over USB only".into())),
            };
            drop(m);
            if let Some(also) = again {
                reach_again(addr, also.as_deref(), &ev).await?;
            }
            Ok(code)
        }
    }
}

/// A command that changes what can cut this client off the speaker over the network (`spec::net::provisional`): the
/// speaker keeps it once the client connects again, else it goes back (docs/protocol/net.md). Some: it does, with the
/// speaker's new address when the command sets one.
fn cuts_off(cmd: &Cmd) -> Option<Option<String>> {
    use zd1_host::spec::net::provisional;
    match cmd {
        Cmd::Ip { address, .. } => Some(address.split_once('/').map(|(a, _)| a.to_string())),
        Cmd::Wifi { ssid: Some(_), .. } | Cmd::Wifi { off: true, .. } | Cmd::Reset { yes: true, .. } => Some(None),
        Cmd::Settings { key: Some(k), value: Some(_), .. } if provisional(k) => Some(None),
        Cmd::Settings { import: Some(_), .. } => Some(None),
        _ => None,
    }
}

/// Connect again after a provisional change, at `addr` or the address the command set, until the speaker answers
/// (then the change is kept) or its time runs out (then it goes back by itself).
async fn reach_again(addr: &str, also: Option<&str>, ev: &Rc<dyn Events>) -> Result<()> {
    let port = addr.rsplit_once(':').map(|(_, p)| format!(":{p}")).unwrap_or_default();
    let mut at = vec![addr.to_string()];
    at.extend(also.filter(|a| !addr.starts_with(*a)).map(|a| format!("{a}{port}")));
    let connect = async |a: &str| net::connect(a, Rc::new(zd1_host::Quiet)).await;
    zd1_host::net::reach_again(&at, &**ev, connect).await.map(drop)
}

async fn run<B: Bus>(bus: &B, cli: Cli) -> Result<i32> {
    let term = Rc::new(Term::default());
    term.show_log(cli.log);
    let ev: Rc<dyn Events> = term.clone();
    let open = |backlog| open_mcu(bus, cli.wait, ev.clone(), backlog);
    match cli.cmd {
        Cmd::Dfu { cmd } => return dfu::dfu_cmd(bus, cmd, ev.clone()).await,
        Cmd::Flash { image, unit } => return dfu::mcu_flash(bus, image, unit, ev).await,
        Cmd::Install { bcd, no_bcd, mcu, system, unit, yes } => {
            let bcd = if no_bcd { None } else { Some(read(&bcd.unwrap_or_else(|| repo().join("emu/img/os/os.bcd")))?) };
            let mcu_path = mcu.unwrap_or_else(|| repo().join("mcu/result/zd1.hex"));
            let img = McuImage::parse(&mcu_path.display().to_string(), &read(&mcu_path)?)?;
            let system = match &bcd {
                Some(_) => None,
                None => Some(read(&system.unwrap_or_else(|| repo().join("emu/img/os/system.cpio.gz")))?),
            };
            let want = img.ident().map_or("unknown".into(), |i| i.version);
            println!(
                "install: MCU firmware {want} ({}), {}",
                mcu_path.display(),
                match (&bcd, &system) {
                    (Some(b), _) => format!("the boot image ({} bytes) and the system it carries", b.len()),
                    (None, Some(s)) => format!("system {} ({} bytes)", zd1_host::image::system_version(s)?, s.len()),
                    (None, None) => unreachable!("one of them"),
                }
            );
            if !yes {
                println!("dry run: --yes to install");
                return Ok(0);
            }
            let dir = files::backup_dir(unit)?;
            term.show_log(true);
            let images = install::Images { bcd: bcd.as_deref(), mcu: &img, system: system.as_deref() };
            install::install(bus, &images, ev.clone(), async |b| files::save_backup(&dir, b, &*ev)).await?;
            return Ok(0);
        }
        Cmd::Rollback { bcd, mcu, unit, yes } => {
            let bcd = read(&bcd)?;
            let img = McuImage::parse(&mcu.display().to_string(), &read(&mcu)?)?;
            println!("rollback: the module image {} bytes, MCU firmware {}", bcd.len(), mcu.display());
            if !yes {
                println!("dry run: --yes to put the stock firmware back on both boards");
                return Ok(0);
            }
            let dir = files::backup_dir(unit)?;
            install::rollback(bus, &bcd, &img, ev.clone(), async |b| files::save_backup(&dir, b, &*ev)).await?;
            return Ok(0);
        }
        Cmd::Upgrade { release, unit, iface, addr: bl2, key, yes } => {
            let conn = upgrade::Conn::Usb(open(false).await?);
            let host =
                CliHost { bus, net: None, unit, iface, bl2, ev: ev.clone(), dir: PathBuf::new(), made: Vec::new() };
            return upgrade_cmd(host, conn, &release, key, yes).await;
        }
        Cmd::Bl2Updater { file: Some(file), addr, iface } => {
            let conn = upgrade::Conn::Usb(open(false).await?);
            let host = CliHost {
                bus,
                net: None,
                unit: None,
                iface,
                bl2: None,
                ev: ev.clone(),
                dir: PathBuf::new(),
                made: Vec::new(),
            };
            return bl2_updater_cmd(host, conn, &file, addr).await;
        }
        Cmd::Update { image, no_start, baud, abort_after, uart, .. } => {
            let mut image = read(&image.unwrap_or_else(|| repo().join("emu/img/os/system.cpio.gz")))?;
            if let Some((_, at)) = zd1_host::image::signed_system(&image) {
                image.drain(..at); // over USB the image itself: the MCU's path takes any
            }
            if image.starts_with(b"bCoD") {
                let mut m = open(false).await?;
                // a module in BL2 with no image to start (a boot image update that stopped): BL2's XModem, no relay;
                // either way the MCU then has the boot image's system (its rescue) install itself into a slot
                let done = if m.call(&msg::Info).await?.mod_state == zd1_host::spec::ModState::Bl2 {
                    install::boot_image_in_bl2(&mut m, &image).await?
                } else {
                    install::boot_image(bus, Some(m), &image, ev.clone()).await?
                };
                return Ok(match done.outcome {
                    update::Outcome::FellBack { .. } => 1,
                    _ => 0,
                });
            }
            if uart {
                return update_uart(bus, cli.wait, &image, baud, !no_start, ev).await;
            }
            term::catch_ctrl_c(); // Ctrl-C sends ABORT
            let mut m = open(false).await?;
            let o =
                update::Options { baud, start: !no_start, abort_after_ms: abort_after.map(|s| (s * 1000.0) as u32) };
            return Ok(match update::system(&mut m, &image, &o).await? {
                update::Outcome::FellBack { .. } => 1,
                _ => 0,
            });
        }
        _ => {}
    }
    let mut m = open(matches!(cli.cmd, Cmd::Log { .. })).await?;
    // what reports its progress in the MCU's log (the module's power-up, the source manager) shows it
    term.show_log(
        cli.log
            || matches!(
                cli.cmd,
                Cmd::Log { .. }
                    | Cmd::Play { .. }
                    | Cmd::Standby
                    | Cmd::Key { .. }
                    | Cmd::Module { .. }
                    | Cmd::Bootloader
                    | Cmd::Reboot
                    | Cmd::Amp { .. }
                    | Cmd::Debug { .. }
            ),
    );
    match speaker_cmd(&mut m, cli.cmd, &ev).await? {
        Ok(code) => Ok(code),
        Err(Cmd::Bootloader) => {
            flash::enter_dfu(bus, Some(m), ev.clone()).await?;
            Ok(0)
        }
        Err(Cmd::BulkTest { mb }) => {
            let mut data = vec![0u8; (mb * 1048576.0) as usize];
            let mut x = zd1_host::seed() | 1; // xorshift: data the MCU can't guess
            for b in data.iter_mut() {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                *b = x as u8;
            }
            let (ok, line) = lab::bulk_test(&mut m, &data).await?;
            println!("{line}");
            Ok(if ok { 0 } else { 1 })
        }
        Err(_) => unreachable!("handled before"),
    }
}

/// What a command does with the speaker over either link (USB, or the network: `--net`); the command back when it is
/// one of USB's own (the bulk pipe, the bootloader).
async fn speaker_cmd<L: Link>(m: &mut Mcu<L>, cmd: Cmd, ev: &Rc<dyn Events>) -> Result<std::result::Result<i32, Cmd>> {
    match cmd {
        Cmd::Info => println!("{}", fmt::info(&m.call(&msg::Info).await?)),
        Cmd::Diag => println!("{}", fmt::diag(&m.call(&msg::Diag).await?)),
        Cmd::Hello => {
            let h = &m.hello;
            println!("{} ({}), board {}, protocol {}, up {} s", h.fw, h.built, h.board, h.proto, h.uptime_ms / 1000);
        }
        Cmd::Log { follow } => {
            while m.poll().await? > 0 {}
            if follow {
                term::catch_ctrl_c();
                m.follow().await?;
            }
        }
        Cmd::Play { what } => {
            m.call(&speaker::select(&what).expect("one of the choices")).await?;
            m.follow_for(300).await?; // its [src] / [wifi] lines
        }
        Cmd::Standby => {
            m.call(&speaker::select("standby").expect("a choice")).await?;
            m.follow_for(300).await?;
        }
        Cmd::Volume { step, bass } => {
            let i = m.call(&msg::Info).await?;
            if step.is_some() || bass.is_some() {
                let bass = bass.map(|l| speaker::bass_preset(l).expect("a level in range")).unwrap_or(i.bass);
                m.call(&msg::Volume { volume: step.unwrap_or(i.volume), bass }).await?;
            } else {
                println!("volume {}/71, bass {}", i.volume, speaker::bass(i.bass));
            }
        }
        Cmd::Key { key } => {
            m.call(&msg::Key { key }).await?;
            m.follow_for(300).await?; // what it did
        }
        Cmd::Amp { mode } => {
            // deny: also at boot (until `amp auto`)
            m.call(&msg::Amp { allow: !matches!(mode, AmpMode::Deny), keep: !matches!(mode, AmpMode::Allow) }).await?;
        }
        Cmd::Prefs { auto_switch, amp_idle, volume_cap } => {
            let bit = |f, on: bool| {
                if on { zd1_host::spec::message("Prefs").and_then(|m| m.mask_bit(f)).unwrap_or(0) } else { 0 }
            };
            let change = bit("auto_switch", auto_switch.is_some())
                | bit("amp_idle_s", amp_idle.is_some())
                | bit("volume_cap", volume_cap.is_some());
            let r = m
                .call(&msg::Prefs {
                    change,
                    auto_switch: auto_switch == Some(OnOff::On),
                    amp_idle_s: amp_idle.unwrap_or(0) * 60,
                    volume_cap: volume_cap.unwrap_or(0),
                })
                .await?;
            println!("{}", fmt::prefs(&r));
        }
        Cmd::Gate { action: None } => println!("{}", speaker::gate(&m.call(&msg::Info).await?)),
        Cmd::Gate { action: Some(GateAction::Unlock) } => {
            ev.prompt(Confirm::Press, "press ON/OFF on the speaker within 30 s (its LED flashes purple)");
            m.call(&msg::Unlock).await?;
            println!("unlocked");
        }
        Cmd::Bl2Updater { .. } => {
            if !upgrade::hold(m, HoldFor::Bl2Web).await? {
                return Err(Error::Mcu(zd1_host::spec::Err::Denied, "nobody held ON/OFF: nothing changed".into()));
            }
            println!(
                "BL2's web updater comes up on the speaker's Ethernet in about a minute (a DHCP lease of its own): \
                 `zd1 bl2web ADDR FILE --yes`, within 20 minutes of the hold on a Zeppelin Air (its main board starts \
                 the module again then, written or not); with nothing written, a power cut goes back (a Lightning \
                 model: ON/OFF held 3 s too)"
            );
        }
        Cmd::Allow => {
            if !upgrade::hold(m, HoldFor::App).await? {
                return Err(Error::Mcu(zd1_host::spec::Err::Denied, "nobody held ON/OFF: nothing changed".into()));
            }
            println!(
                "allowed: the MCU takes an app from the module once, until 60 s after the module's next ready (10 minutes at most)"
            );
        }
        Cmd::Gate { action: Some(a @ (GateAction::Lock | GateAction::Open)) } => {
            let open = matches!(a, GateAction::Open);
            m.call(&msg::Lock { open }).await?;
            println!("gate {}", if open { "open for good" } else { "locked" });
        }
        Cmd::Settings { export: true, .. } => print!("{}", settings::export(m).await?),
        Cmd::Settings { import: Some(f), .. } => {
            let n = settings::import(m, &String::from_utf8_lossy(&read(&f)?)).await?;
            println!("{n} settings written");
        }
        Cmd::Settings { key: None, .. } => {
            for (k, v) in settings::list(m).await? {
                println!("{k:<16} {v}");
            }
        }
        Cmd::Settings { key: Some(k), value: None, .. } => println!("{}", settings::get(m, &k).await?),
        Cmd::Settings { key: Some(k), value: Some(v), .. } if zd1_host::spec::action(&k).is_some() => {
            settings::set(m, &k, &v).await?;
            println!("{k}: done");
        }
        Cmd::Settings { key: Some(k), value: Some(v), .. } => {
            println!("{k} = {}", settings::set(m, &k, &v).await?)
        }
        Cmd::Reset { all, yes } => {
            let what = if all {
                "every setting, the known Wi-Fi networks and AirPlay's pairings"
            } else {
                "every setting (the networks and pairings stay)"
            };
            if !yes {
                return Err(Error::Failed(format!("this puts {what} back to the defaults: again with --yes")));
            }
            settings::reset(m, all).await?;
            println!("back to the defaults: {what}");
        }
        Cmd::Pairings { forget: true } => {
            settings::set(m, "airplay.forget", "yes").await?;
            println!("AirPlay's pairings forgotten");
        }
        Cmd::Pairings { forget: false } => {
            let p = settings::pairings(m).await?;
            if p.is_empty() {
                println!("no controller paired (pairing needs airplay.pin)");
            }
            for c in p {
                println!("{}{}", c.id, if c.admin { "  (admin)" } else { "" });
            }
        }
        Cmd::Paired { forget: Some(id) } => {
            settings::set(m, "net.forget", &id).await?;
            println!("forgot {id}");
        }
        Cmd::Paired { forget: None } => {
            let c = settings::list_of::<_, msg::Controller>(m, zd1_host::spec::Record::Controllers).await?;
            if c.is_empty() {
                println!("no client paired over the network");
            }
            for x in c {
                println!("{}  {:<32} {}", x.id, x.name, x.since);
            }
        }
        Cmd::Servers => {
            let mut s = settings::servers(m).await?;
            if s.is_empty() {
                zd1_host::sleep(2000).await;
                s = settings::servers(m).await?;
            }
            if s.is_empty() {
                println!("no snapserver answered");
            }
            for x in s {
                println!("{:<32} {}:{}", x.name, x.host, x.port);
            }
        }
        Cmd::State => {
            let st = settings::state_msg(m).await?;
            for (f, v) in st.fields() {
                println!("{:<16} {}{}", f.name, settings::shown(f, v), if f.set { "" } else { "  (status)" });
            }
        }
        Cmd::Name { name: None } => println!("{}", settings::get(m, "name").await?),
        Cmd::Name { name: Some(n) } => println!("{}", settings::set(m, "name", &n).await?),
        Cmd::Wifi { off: true, .. } => {
            settings::wifi_off(m).await?;
            println!("Wi-Fi off");
        }
        Cmd::Wifi { scan: true, .. } => {
            // the module answers from its last scan and starts one: a fresh radio's first answer is empty
            let mut nets = settings::scan(m).await?;
            if nets.is_empty() {
                println!("scanning...");
                zd1_host::sleep(5000).await;
                nets = settings::scan(m).await?;
            }
            if nets.is_empty() {
                println!("no network seen");
            }
            for n in nets {
                println!("{:<32} -{:>3} dBm  {}", n.ssid, n.signal, fmt::security(n.security));
            }
        }
        Cmd::Wifi { known: true, .. } => {
            let n = settings::networks(m).await?;
            if n.is_empty() {
                println!("no network known");
            }
            for (i, x) in n.iter().enumerate() {
                println!("{}. {:<32} {}", i + 1, x.ssid, fmt::security(x.security));
            }
        }
        Cmd::Wifi { ssid: Some(ssid), forget: true, .. } => {
            settings::forget(m, &ssid).await?;
            println!("forgot {ssid}");
        }
        Cmd::Wifi { ssid: Some(ssid), first: true, .. } => {
            settings::prefer(m, &ssid).await?;
            println!("{ssid} first");
        }
        Cmd::Wifi { ssid: None, .. } => {
            let st = settings::state(m).await?;
            let known = settings::networks(m).await.unwrap_or_default();
            println!("{}", speaker::wifi(&st, &known).0);
        }
        Cmd::Wifi { ssid: Some(ssid), open, passphrase_file, .. } => {
            let pw = match (&passphrase_file, open) {
                (_, true) => None,
                (Some(f), _) => Some(String::from_utf8_lossy(&read(f)?).lines().next().unwrap_or("").to_string()),
                (None, _) => Some(term::passphrase(&format!("passphrase for {ssid}: "))?),
            };
            let how = pw.as_deref().map_or(settings::Wifi::Open, settings::Wifi::Wpa2);
            settings::join(m, &ssid, how).await?;
            println!("Wi-Fi: {ssid} ({}); the speaker joins it now", if open { "open" } else { "WPA2" });
        }
        Cmd::Ip { address, gateway, dns, eth } => {
            let i = if eth { "eth" } else { "wifi" };
            let mode = match address.as_str() {
                "off" | "dhcp" => address.clone(),
                _ => "static".into(),
            };
            if mode == "static" {
                settings::set(m, &format!("{i}.address"), &address).await?;
                if let Some(g) = gateway {
                    settings::set(m, &format!("{i}.gateway"), &g).await?;
                }
                if let Some(d) = dns {
                    settings::set(m, &format!("{i}.dns"), &d).await?;
                }
            }
            println!("{i}.mode = {}", settings::set(m, &format!("{i}.mode"), &mode).await?);
        }
        Cmd::Receiver { name, state } => {
            let key = name.to_possible_value().unwrap().get_name().to_string();
            let on = state.to_possible_value().unwrap().get_name().to_string();
            println!("{key} {}", settings::set(m, &key, &on).await?);
        }
        Cmd::Slot { op: None, .. } => println!("{}", fmt::boot(&m.call(&msg::BootState).await?)),
        Cmd::Slot { op: Some(op), restart } => {
            let (op, slot) = match op {
                SlotOp::Try { slot } => (
                    BootOp::Try,
                    match slot {
                        TrySlot::A => Slot::A,
                        TrySlot::B => Slot::B,
                        TrySlot::Rescue => Slot::Rescue,
                    },
                ),
                SlotOp::Good { slot } => (
                    BootOp::Good,
                    match slot {
                        GoodSlot::A => Slot::A,
                        GoodSlot::B => Slot::B,
                    },
                ),
                SlotOp::Clear => (BootOp::Clear, Slot::None),
                SlotOp::Install => {
                    return Ok(Ok(match install::system_from_rescue(m).await? {
                        update::Outcome::FellBack { .. } => 1,
                        _ => 0,
                    }));
                }
            };
            println!("{}", fmt::boot(&m.call(&msg::Boot { op, slot, restart }).await?));
        }
        Cmd::Module { op, timeout } => {
            let r = m.call(&msg::Module { op, timeout_s: timeout }).await?;
            println!("module {}, status 0x{:04x}{}", r.state, r.status, if r.ok { "" } else { " (FAILED)" });
            return Ok(Ok(if r.ok { 0 } else { 1 }));
        }
        Cmd::Reg { op: RegOp::Read { reg, v } } => {
            let d = m.call(&msg::ModRead { reg, v }).await?.data;
            println!(
                "reg 0x{reg:02x}: {}  |{}|",
                d.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" "),
                d.iter().map(|x| if (32..127).contains(x) { *x as char } else { '.' }).collect::<String>()
            );
        }
        Cmd::Reg { op: RegOp::Write { reg, data, v } } => {
            if !v && data.0.len() != 2 {
                return Err(Error::Failed("an F register takes two bytes (--v: a V payload)".into()));
            }
            m.call(&msg::ModWrite { reg, v, data: data.0 }).await?;
        }
        Cmd::Debug { mode } => {
            m.call(&msg::Debug { mode }).await?;
            println!("the module OS's debug services: {mode}");
        }
        Cmd::Peek { addr, len, words, out } => {
            let mut d = Vec::with_capacity(len as usize);
            while (d.len() as u32) < len {
                let at = addr + d.len() as u32;
                let n = (len - d.len() as u32).min(PEEK_MAX) as u16;
                d.extend(m.call(&msg::Peek { addr: at, len: n, words }).await?.data);
                if out.is_some() {
                    eprint!("\r  read {}/{} bytes", d.len(), len);
                }
            }
            if let Some(path) = out {
                eprintln!();
                write(&path, &d)?;
                let sha = zd1_host::hex(&zd1_host::sha256(&d));
                println!("{} bytes from 0x{addr:08x} into {} (sha256 {sha})", d.len(), path.display());
                return Ok(Ok(0));
            }
            for (i, row) in d.chunks(16).enumerate() {
                let cells: Vec<String> = if words {
                    row.chunks(4).map(zd1_host::hex).collect()
                } else {
                    row.iter().map(|x| format!("{x:02x}")).collect()
                };
                println!("{:08x}: {}", addr + 16 * i as u32, cells.join(" "));
            }
        }
        Cmd::Poke { addr, data, words } => {
            m.call(&msg::Poke { addr, data: data.0, words }).await?;
        }
        Cmd::Reboot => {
            m.call(&msg::Reboot).await?;
        }
        Cmd::Console { action: None } => term::console(m).await?,
        Cmd::Console { action: Some(ConsoleAction::Run { timeout, cmds }) } => {
            let mut sh = console::Shell::open(m).await?;
            let mut status = 0;
            for c in &cmds {
                let (out, s) = sh.run(c, timeout * 1000).await?;
                if !out.is_empty() {
                    println!("{out}");
                }
                status = s;
            }
            sh.close().await?;
            return Ok(Ok(status));
        }
        Cmd::Console { action: Some(ConsoleAction::Log) } => {
            term::catch_ctrl_c();
            m.console_open(true).await?;
            let mut o = std::io::stdout();
            while !ev.cancelled() {
                if m.poll().await? == 0 {
                    m.sleep(20).await;
                }
                use std::io::Write as _;
                let _ = o.write_all(&m.console_take()).and_then(|_| o.flush());
            }
            m.console_open(false).await?;
        }
        Cmd::Xmodem { image, in_bl2, blocks } => {
            for l in xmodem::xm_install(m, &read(&image)?, in_bl2, blocks).await? {
                println!("{l}");
            }
        }
        other => return Ok(Err(other)),
    }
    Ok(Ok(0))
}

/// What zd1 brings to host/core's `upgrade`: its USB bus, `--net`'s sessions, its HTTP to BL2's web updater, the
/// release's files (in `dir`, or made here: `made`, a system signed with --key), the unit's backups.
struct CliHost<'a, B: Bus> {
    bus: &'a B,
    net: Option<String>,
    dir: PathBuf,
    made: Vec<(String, Vec<u8>)>,
    unit: Option<PathBuf>,
    iface: Option<String>,
    /// where BL2's web updater answers, when that isn't the module's Ethernet address (--addr)
    bl2: Option<String>,
    ev: Rc<dyn Events>,
}

impl Default for CliHost<'_, NusbBus> {
    fn default() -> Self {
        CliHost {
            bus: &NusbBus,
            net: None,
            dir: PathBuf::new(),
            made: Vec::new(),
            unit: None,
            iface: None,
            bl2: None,
            ev: Rc::new(zd1_host::Quiet),
        }
    }
}

impl<B: Bus> upgrade::Host for CliHost<'_, B> {
    type Bus = B;
    type Sock = net::TcpWs;
    type Http = http::Tcp;

    fn bus(&self) -> &B {
        self.bus
    }

    async fn net(&self, addr: Option<&str>, ev: Rc<dyn Events>) -> Result<Mcu<zd1_host::net::NetLink<net::TcpWs>>> {
        let addr = addr.or(self.net.as_deref()).ok_or_else(|| Error::Failed("no network address (--net)".into()))?;
        net::connect(addr, ev).await
    }

    fn updater_at(&self, eth: &str) -> String {
        self.bl2.clone().unwrap_or_else(|| eth.into())
    }

    fn http(&self, addr: &str, timeout_ms: u32) -> http::Tcp {
        let (host, port) = match addr.rsplit_once(':').and_then(|(h, p)| Some((h, p.parse().ok()?))) {
            Some((h, p)) => (h, p),
            None => (addr, 80),
        };
        http::Tcp { host: host.into(), port, iface: self.iface.clone(), timeout_ms }
    }

    async fn image(&self, img: &upgrade::Image) -> Result<Vec<u8>> {
        match self.made.iter().find(|(name, _)| *name == img.file) {
            Some((_, data)) => Ok(data.clone()),
            None => read(&self.dir.join(&img.file)),
        }
    }

    async fn keep(&self, b: &zd1_host::backup::Backup) -> Result<()> {
        files::save_backup(&files::backup_dir(self.unit.clone())?, b, &*self.ev)
    }
}

/// `zd1 upgrade`: what the speaker runs against the release, the plan, and with `yes` its run.
async fn upgrade_cmd<B: Bus>(
    mut host: CliHost<'_, B>,
    mut conn: upgrade::Conn<B::Dev, net::TcpWs>,
    release: &[PathBuf],
    key: Option<PathBuf>,
    yes: bool,
) -> Result<i32> {
    let (dir, mut releases) = files::release(release)?;
    host.dir = dir;
    // over the network a system must be signed: with --key, this release's is signed here
    if let (Some(key), Some(rel)) = (key, releases.first_mut())
        && rel.signed.is_none()
        && let Some(system) = rel.system.clone()
    {
        let signed = zd1_host::image::sign_system(&read(&host.dir.join(&system.file))?, &signing_key(&key)?)?;
        rel.signed = Some(upgrade::Image { file: "(signed here)".into(), sha256: String::new(), ..system });
        host.made.push(("(signed here)".into(), signed));
    }
    let rel = &releases[0];
    let names = |i: &Option<upgrade::Image>| i.as_ref().map_or("none", |i| i.version.as_str()).to_string();
    println!(
        "release {}: system {}{}, main board {}, boot image {}{}",
        rel.version,
        names(&rel.system),
        if rel.signed.is_some() { " (signed too)" } else { "" },
        names(&rel.mcu),
        names(&rel.bcd),
        if rel.fw.is_empty() {
            String::new()
        } else {
            format!(", B&W's updater's file for {}", rel.fw.keys().cloned().collect::<Vec<_>>().join(" and "))
        }
    );
    // a module that starts is judged once it is up: two minutes for that (a run waits by itself)
    let t0 = zd1_host::now_ms();
    let (seen, o) = loop {
        let seen = on!(&mut conn, m => upgrade::see(m, false).await)?;
        let o = upgrade::outlook(&seen, &releases);
        let slow = on!(&conn, m => m.slow()) as f64;
        if o.is_some() || yes || zd1_host::now_ms() - t0 > 120_000.0 * slow {
            break (seen, o);
        }
        host.ev.wait("the module starting", ((zd1_host::now_ms() - t0) / 1000.0) as u64);
        on!(&conn, m => m.sleep(2000).await);
    };
    println!("the speaker: main board {}, module {} ({})", seen.info.fw, seen.info.mod_state, seen.info.mod_os);
    let Some(o) = o else {
        if !yes {
            println!("the module isn't up ({}): the plan once it is", seen.info.mod_state);
            return Ok(1);
        }
        return finish(upgrade::run(&host, conn, &releases, false, host.ev.clone()).await.0, &*host.ev);
    };
    let behind: Vec<&str> = [
        (o.facts.boot, "the module's boot image"),
        (o.facts.system, "the module's system"),
        (o.facts.mcu, "the main board's firmware"),
    ]
    .iter()
    .filter_map(|&(b, what)| b.then_some(what))
    .collect();
    if !o.behind() {
        println!("up to date");
        return Ok(0);
    }
    println!(
        "behind: {}",
        if behind.is_empty() {
            "nothing, but the module isn't on a system of its own".into()
        } else {
            behind.join(", ")
        }
    );
    println!("the plan (about {} min):", o.plan.secs.div_ceil(60));
    // a run reads its plan out itself
    for (k, s) in o.plan.steps.iter().enumerate().filter(|_| !yes) {
        println!("  {}. [{}] {}", k + 1, s.route.name(), s.says());
    }
    if o.left.any() {
        println!("left: {}", o.left.says());
    }
    if o.plan.steps.is_empty() {
        return Ok(1);
    }
    if !yes {
        println!("dry run: --yes to run it");
        return Ok(0);
    }
    // a route that writes the main board keeps a backup first: where, before anything starts
    if o.plan.steps.iter().any(|s| matches!(s.route, plan::Route::Dfu | plan::Route::Install)) {
        files::backup_dir(host.unit.clone())?;
    }
    term::catch_ctrl_c();
    finish(upgrade::run(&host, conn, &releases, false, host.ev.clone()).await.0, &*host.ev)
}

/// A run's report, said; 1 when it stopped early or left something behind.
fn finish(r: Result<upgrade::Report>, ev: &dyn Events) -> Result<i32> {
    let r = r?;
    ev.step(&r.says());
    Ok(if r.stopped.is_some() || r.left.any() { 1 } else { 0 })
}

/// `zd1 bl2-updater FILE`: BL2's web updater started from our firmware and given FILE, start to end (host/core's
/// `upgrade::through_bl2`), at `addr` or the module's Ethernet address now.
async fn bl2_updater_cmd<B: Bus>(
    host: CliHost<'_, B>,
    mut conn: upgrade::Conn<B::Dev, net::TcpWs>,
    file: &std::path::Path,
    addr: Option<String>,
) -> Result<i32> {
    let data = read(file)?;
    let addr = match addr {
        Some(a) => a,
        None => {
            let st = on!(&mut conn, m => settings::state(m).await)?;
            if !st.eth_link || st.eth_ip.is_empty() {
                return Err(Error::Failed("the module has no address on its Ethernet: --addr".into()));
            }
            st.eth_ip
        }
    };
    let name = file.file_name().map_or("image".into(), |n| n.to_string_lossy().into_owned());
    term::catch_ctrl_c();
    match upgrade::through_bl2(&host, conn, &addr, &data, &name, None, host.ev.clone()).await.0? {
        true => Ok(0),
        false => Err(Error::Mcu(zd1_host::spec::Err::Denied, "nobody held ON/OFF: nothing changed".into())),
    }
}

async fn open_mcu<B: Bus>(bus: &B, wait: f64, ev: Rc<dyn Events>, backlog: bool) -> Result<Mcu<B::Dev>> {
    let mut waited = 0.0;
    loop {
        if let Some(m) = Mcu::open(bus, ev.clone(), backlog).await? {
            return Ok(m);
        }
        if waited >= wait {
            return Err(Error::Device(format!(
                "the speaker is not on USB as {:04X}:{:04X} (our MCU firmware); in DFU it is \
                                              03EB:2FF8",
                zd1_host::spec::usb::VID,
                zd1_host::spec::usb::PID
            )));
        }
        bus.sleep(300).await; // in the bus's time (the emulator's: its own)
        waited += 0.3;
    }
}

async fn update_uart<B: Bus>(
    bus: &B,
    wait: f64,
    image: &[u8],
    baud: u32,
    start: bool,
    ev: Rc<dyn Events>,
) -> Result<i32> {
    let addr = std::env::var("ZD1_MODCON_EMU")
        .map_err(|_| Error::Failed("--uart: the emulator's console (ZD1_MODCON_EMU)".into()))?;
    let mut s = std::net::TcpStream::connect(&addr).map_err(|e| Error::Device(format!("{addr}: {e}")))?;
    s.set_read_timeout(Some(std::time::Duration::from_millis(50))).ok();
    let slot = update::via_console(&mut s, image, baud, &*ev)?;
    if !start {
        return Ok(0);
    }
    if EmuBus::from_env().is_none() {
        println!("no MCU in this run: start it with the MCU (`zd1 slot try {slot} --restart`)");
        return Ok(0);
    }
    let mut m = open_mcu(bus, wait, ev, false).await?;
    Ok(match update::start_once(&mut m, slot).await? {
        update::Outcome::Running(_) => 0,
        _ => 1,
    })
}
