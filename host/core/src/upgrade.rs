//! A speaker brought to a release (docs/module/updater.md, The flows; docs/web.md, Updates), for `zd1 upgrade` and the
//! page alike: what the speaker says ([`see`]) and the release's index ([`releases`]) make the plan's facts
//! ([`facts`]); [`run`] takes the first route of the cheapest plan ([`crate::plan`]), runs it with the flows there are
//! (`update`, `flash`, `install`, `bl2web`), reads the speaker again and plans again, until nothing is left that a
//! route brings. A run that stopped half way (the person away, the program closed, a route that failed) is picked up
//! the same way: from where the speaker is.
//!
//! Nothing is taken on trust between two routes: a route that ran and is planned again didn't bring what the plan
//! counted on, and the run ends there saying so; a hold of ON/OFF nobody gave ends it with what was done. What a
//! front-end brings is its [`Host`]: the USB bus, a network session, HTTP to BL2's web updater, the release's files,
//! where an MCU backup is kept.

use crate::backup::Backup;
use crate::bl2web::{self, Bl2};
use crate::image::McuImage;
use crate::link::Link;
use crate::net::{NetLink, Socket};
use crate::plan::{self, Facts, Has, Left, Module, Plan, Route, Step};
use crate::spec::{self, BootOp, HoldFor, ModOp, ModState, Model};
use crate::update::{self, Outcome};
use crate::usb::{Bus, Usb, wait_open};
use crate::{Confirm, Error, Events, Mcu, Result, flash, install, msg, settings};
use std::collections::BTreeMap;
use std::rc::Rc;

/// One image of a release, as the index names it (`zd1 image`'s line).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    /// its file, beside the index
    pub file: String,
    /// what the speaker says when it runs it: the system's commit, the MCU firmware's and the boot image's identity
    pub version: String,
    /// a `.fw`: the identity of the boot image in it
    pub boot: String,
    /// in hex; empty: not checked
    pub sha256: String,
}

/// A release: its images (those it has).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// the module's system (USB)
    pub system: Option<Image>,
    /// ... signed for the network
    pub signed: Option<Image>,
    /// the Zeppelin Air's boot image
    pub bcd: Option<Image>,
    /// the main board's firmware (DFU)
    pub mcu: Option<Image>,
    /// the `.fw` for B&W's updater (both chips), one for each model that has that updater: by the model's short name
    /// (`image::model_key`: "zd1l", "a7")
    pub fw: BTreeMap<String, Image>,
}

/// The releases of an index (`images/index.json`: docs/web.md, Releases), newest first: the first is the one a
/// speaker is brought to, the others say what an older speaker runs.
pub fn releases(index: &str) -> Result<Vec<Release>> {
    let bad = |why: &str| Error::Failed(format!("the releases' index: {why}"));
    let j: serde_json::Value = serde_json::from_str(index).map_err(|e| bad(&e.to_string()))?;
    let list = j["releases"].as_array().ok_or_else(|| bad("no `releases` list"))?;
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    let image = |v: &serde_json::Value| {
        v["file"].as_str().map(|file| Image {
            file: file.into(),
            version: text(&v["version"]),
            boot: text(&v["boot"]),
            sha256: text(&v["sha256"]),
        })
    };
    // the `.fw`s by model (`fw: { zd1l: {..}, a7: {..} }`); one alone (`fw: { file, .. }`) is the model it says, the
    // Lightning model's from before it said
    let fws = |v: &serde_json::Value| -> BTreeMap<String, Image> {
        match (image(v), v.as_object()) {
            (Some(one), _) => [(v["model"].as_str().unwrap_or("zd1l").to_string(), one)].into(),
            (None, Some(by_model)) => by_model.iter().filter_map(|(k, v)| Some((k.clone(), image(v)?))).collect(),
            (None, None) => BTreeMap::new(),
        }
    };
    Ok(list
        .iter()
        .map(|r| Release {
            version: text(&r["version"]),
            system: image(&r["system"]),
            signed: image(&r["signed"]),
            bcd: image(&r["bcd"]),
            mcu: image(&r["mcu"]),
            fw: fws(&r["fw"]),
        })
        .collect())
}

/// The `.fw` of `rel` for the speaker `seen` is (one whose main board has B&W's "Net HBL"): its model's; a firmware
/// too old to say its model that refused `Dfu` is from when the Lightning model was the only such one.
pub fn fw_for<'a>(rel: &'a Release, seen: &Seen) -> Option<&'a Image> {
    rel.fw.get(match seen.info.model {
        Model::Zd1 | Model::Unknown => "zd1l",
        m => crate::image::model_key(m),
    })
}

/// The first release whose system removes the MCU app it staged once the main board runs it: before it (or with the
/// main board on another app) one is staged, which a rescue from before it serves B&W's bootloader instead of
/// starting BL2 (docs/mcu/bootloader-hbl.md).
pub const FIRST_UNSTAGING: &str = "0.5.1";

/// What the speaker says, for the plan.
#[derive(Clone, Debug)]
pub struct Seen {
    pub info: msg::InfoReply,
    /// the module OS's State record (None: the module isn't up as our OS, or the record couldn't be read)
    pub state: Option<msg::State>,
    /// over the network
    pub net: bool,
    /// the main board's firmware takes an app from the module after a hold (`Hold`, `Allow` before it)
    pub allow: bool,
    /// ... and has `Hold` (BL2's web updater on either model)
    pub hold: bool,
    /// ... or `Bl2Updater` (a Lightning model's, before `Hold`)
    pub bl2_updater: bool,
    /// it refused `Dfu` (a firmware too old to say its model: one whose bootloader has no USB DFU)
    pub no_dfu: bool,
}

/// Read what the plan needs from the speaker. `no_dfu`: it refused `Dfu` before.
pub async fn see<L: Link>(m: &mut Mcu<L>, no_dfu: bool) -> Result<Seen> {
    let info = m.call(&msg::Info).await?;
    let state = match info.mod_state {
        ModState::Ready => settings::state(m).await.ok(),
        _ => None,
    };
    Ok(Seen {
        info,
        state,
        net: m.link.network(),
        allow: m.supports("Allow") || m.supports("Hold"),
        hold: m.supports("Hold"),
        bl2_updater: m.supports("Bl2Updater"),
        no_dfu,
    })
}

/// The module OS's version and kind (`Info.mod_os`: "zd1-os VERSION KIND").
fn os_of(mod_os: &str) -> (&str, &str) {
    let mut w = mod_os.split(' ').skip(1);
    (w.next().unwrap_or(""), w.next().unwrap_or(""))
}

/// The plan's facts from what the speaker says and the releases (the first: the one it is brought to). None while
/// the module starts (it is judged once it is up), on a module whose link protocol isn't the main board's, or with
/// no release.
pub fn facts(seen: &Seen, releases: &[Release]) -> Option<Facts> {
    let (rel, i) = (releases.first()?, &seen.info);
    let (os, kind) = os_of(&i.mod_os);
    let module = match i.mod_state {
        ModState::Ready if kind == "rescue" => Module::Rescue,
        ModState::Ready => Module::Os,
        ModState::Bl2 => Module::Bl2,
        ModState::Stock => Module::Stock,
        _ => return None,
    };
    let ours = matches!(module, Module::Os | Module::Rescue);
    // the record of this start (one from before the module last started names another `os`)
    let state = seen.state.as_ref().filter(|st| ours && st.os == i.mod_os);
    // a main board that takes no firmware over USB (B&W's "Net HBL": the Lightning model, the A7), and the `.fw` the
    // release has for it
    let hbl = !matches!(i.model, Model::Zd1 | Model::Unknown) || seen.no_dfu;
    let fw = fw_for(rel, seen).filter(|_| hbl);
    fn version(img: &Option<Image>) -> Option<&str> {
        img.as_ref().map(|x| x.version.as_str()).filter(|v| !v.is_empty())
    }
    // the boot image the release brings this model: the `.bcd`'s identity, or the one in the `.fw`
    let boot_new = match fw.map(|f| f.boot.as_str()).filter(|b| !b.is_empty()) {
        Some(b) => Some(b),
        None => version(&rel.bcd),
    };
    // where the running system and the first unstaging release stand in the list (versions don't order)
    let at = releases.iter().position(|r| module == Module::Os && version(&r.system) == Some(os));
    let first = releases.iter().position(|r| r.version == FIRST_UNSTAGING);
    let unstaged = at.is_some_and(|a| first.is_none_or(|f| a <= f) && version(&releases[a].mcu) == Some(&i.fw));
    Some(Facts {
        model: if hbl { plan::Model::Hbl } else { plan::Model::Dfu },
        link: if seen.net { plan::Link::Net } else { plan::Link::Usb },
        module,
        // not known (no State record) counts as not behind: nothing is rewritten on a guess
        boot: if ours { boot_new.is_some_and(|b| state.is_some_and(|st| st.boot != b)) } else { true },
        system: version(&rel.system).is_some_and(|v| module != Module::Os || v != os),
        // the main board's firmware as the release names it: its own file, or the one in this model's `.fw`
        mcu: version(&rel.mcu).or(fw.map(|f| f.version.as_str()).filter(|v| !v.is_empty())).is_some_and(|v| v != i.fw),
        rescue_is_release: module == Module::Rescue && version(&rel.system) == Some(os),
        ethernet: state.is_some_and(|st| st.eth_link && !st.eth_ip.is_empty()),
        allow: seen.allow,
        updater: seen.hold || (hbl && seen.bl2_updater),
        staged: !unstaged,
        has: Has {
            system: rel.system.is_some(),
            signed: rel.signed.is_some(),
            bcd: rel.bcd.is_some(),
            mcu: rel.mcu.is_some(),
            fw: fw.is_some(),
        },
    })
}

/// The update as a front-end shows it before it runs: the facts, the plan without routes by hand, what that leaves.
#[derive(Clone, Debug)]
pub struct Outlook {
    pub facts: Facts,
    pub plan: Plan,
    pub left: Left,
}

impl Outlook {
    /// Something is behind the release, or the module isn't on a system of its own (an install that stopped).
    pub fn behind(&self) -> bool {
        let f = &self.facts;
        f.boot || f.system || f.mcu || f.module != Module::Os
    }
}

/// [`facts`], planned.
pub fn outlook(seen: &Seen, releases: &[Release]) -> Option<Outlook> {
    let facts = facts(seen, releases)?;
    let plan = plan::plan(&facts, false);
    let left = plan::left(&facts, &plan);
    Some(Outlook { facts, plan, left })
}

/// The speaker over one of its links (one per run or front-end: its size is no matter).
#[allow(clippy::large_enum_variant)]
pub enum Conn<U: Usb, S: Socket> {
    Usb(Mcu<U>),
    Net(Mcu<NetLink<S>>),
}

/// `$body` with `$m` the speaker's [`Mcu`], whichever its link.
#[macro_export]
macro_rules! on {
    ($c:expr, $m:ident => $body:expr) => {
        match $c {
            $crate::upgrade::Conn::Usb($m) => $body,
            $crate::upgrade::Conn::Net($m) => $body,
        }
    };
}

/// What a front-end brings to a run.
#[allow(async_fn_in_trait)]
pub trait Host {
    type Bus: Bus;
    type Sock: Socket;
    type Http: bl2web::Http;
    /// USB: the speaker comes back on it after its bootloader.
    fn bus(&self) -> &Self::Bus;
    /// A session over the network: where this run's was (None), or with our software at `addr` (one that needn't be
    /// paired: whether it answers is the question).
    async fn net(&self, addr: Option<&str>, ev: Rc<dyn Events>) -> Result<Mcu<NetLink<Self::Sock>>>;
    /// Where BL2's web updater answers, HOST[:PORT]: the module's Ethernet address `eth` (BL2 asks DHCP for itself,
    /// usually the same lease) unless the front-end knows better.
    fn updater_at(&self, eth: &str) -> String {
        eth.into()
    }
    /// HTTP to BL2's web updater at `addr`, each request within `timeout_ms` (0: as long as it takes).
    fn http(&self, addr: &str, timeout_ms: u32) -> Self::Http;
    /// A release's image.
    async fn image(&self, img: &Image) -> Result<Vec<u8>>;
    /// Keep the MCU's backup, before anything is written to it.
    async fn keep(&self, b: &Backup) -> Result<()>;
}

type Dev<H> = <<H as Host>::Bus as Bus>::Dev;
/// A [`Host`]'s connection.
pub type ConnOf<H> = Conn<Dev<H>, <H as Host>::Sock>;

/// How a run ended.
#[derive(Clone, Debug)]
pub struct Report {
    /// what went on, in order
    pub done: Vec<String>,
    /// what is still behind the release, and how it could get there
    pub left: Left,
    /// why it ended before the plan did (nobody held ON/OFF): the rest when someone is at the speaker
    pub stopped: Option<String>,
    /// the main board refused `Dfu` (a firmware too old to say its model): the plan went the module's way
    pub no_dfu: bool,
}

impl Report {
    /// In a sentence.
    pub fn says(&self) -> String {
        let done =
            if self.done.is_empty() { "Nothing to do".to_string() } else { format!("Done: {}", self.done.join(", ")) };
        let rest = match &self.stopped {
            Some(why) => format!(" {why}"),
            None if self.left.any() => format!(" {}", self.left.says()),
            None => String::new(),
        };
        format!("{done}.{rest}")
    }
}

/// A person at the speaker allows `action` (ON/OFF held 5 s within 30 s: `Hold`, or the request it had before that):
/// false when nobody did.
pub async fn hold<L: Link>(m: &mut Mcu<L>, action: HoldFor) -> Result<bool> {
    let updater = action == HoldFor::Bl2Web;
    m.events().prompt(
        if updater { Confirm::Updater } else { Confirm::Allow },
        if updater {
            "start the speaker's updater: hold ON/OFF on it for 5 s within 30 s, while its LED flashes amber, then let go"
        } else {
            "allow the main board's firmware from the module: hold ON/OFF on the speaker for 5 s within 30 s, while \
             its LED flashes amber"
        },
    );
    let r = if m.supports("Hold") {
        m.call(&msg::Hold { action }).await.map(drop)
    } else if updater {
        m.call(&msg::Bl2Updater).await.map(drop)
    } else {
        m.call(&msg::Allow).await.map(drop)
    };
    match r {
        Ok(()) => Ok(true),
        Err(Error::Mcu(spec::Err::Denied, _)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// The speaker went away under a call: gone, or a transfer that failed or timed out with it.
fn gone(e: &Error) -> bool {
    matches!(e.code(), "GONE" | "DEVICE" | "TIMEOUT")
}

fn fell_back(slot: spec::Slot, now: spec::Slot) -> Error {
    Error::Failed(format!("the system in slot {slot} didn't come up: the module is back on slot {now}"))
}

/// A route's end: on to the next plan, or the run ends here (and why).
enum Go {
    On,
    Stop(String),
}

struct Run<'a, H: Host> {
    host: &'a H,
    ev: Rc<dyn Events>,
    releases: &'a [Release],
    conn: Option<ConnOf<H>>,
    /// the link this run is on: where the speaker is looked for again
    net: bool,
    /// how many times slower the speaker's time runs (the emulator's)
    slow: f64,
    no_dfu: bool,
    done: Vec<String>,
}

/// Bring the speaker on `conn` to the first of `releases`: plan, run the first route, read the speaker, plan again.
/// `no_dfu`: it refused `Dfu` before. The report, and the connection when the run ended with one (else the speaker is
/// to be connected again: it left under a route that failed).
pub async fn run<H: Host>(
    host: &H,
    conn: ConnOf<H>,
    releases: &[Release],
    no_dfu: bool,
    ev: Rc<dyn Events>,
) -> (Result<Report>, Option<ConnOf<H>>) {
    let net = matches!(conn, Conn::Net(_));
    let mut r = Run { host, ev, releases, conn: Some(conn), net, slow: 1.0, no_dfu, done: Vec::new() };
    let report = r.run().await;
    (report, r.conn)
}

/// BL2's web updater started from our firmware and given `data` (named `name`), start to end, as [`run`]'s routes do
/// it (`zd1 bl2-updater FILE`): the hold, the updater awaited at `addr` (the module's Ethernet address: BL2 asks DHCP
/// for itself, usually the same lease), the file, its write followed where the answers can be read, the speaker back
/// on a system from a slot (`want`: that version, when it is known). False: nobody held ON/OFF.
pub async fn through_bl2<H: Host>(
    host: &H,
    conn: ConnOf<H>,
    addr: &str,
    data: &[u8],
    name: &str,
    want: Option<&str>,
    ev: Rc<dyn Events>,
) -> (Result<bool>, Option<ConnOf<H>>) {
    let net = matches!(conn, Conn::Net(_));
    let mut r = Run { host, ev, releases: &[], conn: Some(conn), net, slow: 1.0, no_dfu: false, done: Vec::new() };
    let done = async {
        let model = on!(r.conn.as_mut().expect("given"), m => m.call(&msg::Info).await)?.model;
        let hbl = !matches!(model, Model::Zd1 | Model::Unknown);
        Ok(matches!(r.bl2(hbl, addr, data, name, want).await?, Go::On))
    }
    .await;
    (done, r.conn)
}

impl<H: Host> Run<'_, H> {
    async fn run(&mut self) -> Result<Report> {
        if self.releases.is_empty() {
            return Err(Error::Failed("no release to bring the speaker to".into()));
        }
        let mut ran: Vec<Route> = Vec::new();
        let mut stopped = None;
        loop {
            let (seen, facts) = self.settle().await?;
            let p = plan::plan(&facts, false);
            let report = |me: &Self, stopped| Report {
                done: me.done.clone(),
                left: plan::left(&facts, &p),
                stopped,
                no_dfu: me.no_dfu,
            };
            if stopped.is_some() {
                return Ok(report(self, stopped));
            }
            let Some(st) = p.steps.first() else { return Ok(report(self, None)) };
            if ran.contains(&st.route) {
                return Err(Error::Failed(format!(
                    "the route {} ran, and {} still behind the release: the speaker is as its diagnostics say, \
                     nothing more was tried",
                    st.route.name(),
                    brings(st)
                )));
            }
            if ran.is_empty() {
                for (k, s) in p.steps.iter().enumerate() {
                    self.ev.step(&format!("{}. {}", k + 1, s.says()));
                }
            }
            self.ev.phase(ran.len() + 1, ran.len() + p.steps.len(), st.route.def().phase);
            match self.route(st, &seen).await {
                Ok(Go::On) => ran.push(st.route),
                Ok(Go::Stop(why)) => stopped = Some(why),
                // a firmware too old to say its model, on one whose bootloader has no USB DFU: the module's way
                Err(e) if !self.no_dfu && e.to_string().contains("no USB DFU") => {
                    self.ev.step("this main board takes no firmware over USB: its firmware comes from the module");
                    self.no_dfu = true;
                }
                Err(e) => return Err(e),
            }
            if self.ev.cancelled() {
                return Err(Error::Cancelled);
            }
        }
    }

    /// Wait `ms` in the speaker's time (the bus's without a connection).
    async fn pause(&self, ms: u32) {
        match &self.conn {
            Some(c) => on!(c, m => m.sleep(ms).await),
            None if self.net => crate::sleep(ms).await,
            None => self.host.bus().sleep(ms).await,
        }
    }

    fn late(&self, t0: f64, ms: f64) -> bool {
        crate::now_ms() - t0 > ms * self.slow
    }

    fn usb(&mut self) -> Result<&mut Mcu<Dev<H>>> {
        match self.conn.as_mut() {
            Some(Conn::Usb(m)) => Ok(m),
            _ => Err(Error::Failed("over USB only: connect the speaker with a cable for this".into())),
        }
    }

    /// The USB connection, given up to a flow that ends it (the bootloader).
    fn take_usb(&mut self) -> Result<Mcu<Dev<H>>> {
        match self.conn.take() {
            Some(Conn::Usb(m)) => Ok(m),
            c => {
                self.conn = c;
                Err(Error::Failed("over USB only: connect the speaker with a cable for this".into()))
            }
        }
    }

    /// One try at the speaker on this run's link (None: not there now).
    async fn open(&self) -> Option<ConnOf<H>> {
        if self.net {
            self.host.net(None, self.ev.clone()).await.ok().map(Conn::Net)
        } else {
            Mcu::open(self.host.bus(), self.ev.clone(), false).await.ok().flatten().map(Conn::Usb)
        }
    }

    /// The speaker again on this run's link within `ms`, after `what` took it away.
    async fn back(&mut self, what: &str, ms: u32) -> Result<()> {
        let lost =
            || Error::Device(format!("the speaker didn't come back after {what}: connect it again, then update again"));
        if !self.net {
            let d = wait_open(
                self.host.bus(),
                spec::usb::VID,
                spec::usb::PID,
                crate::mcu::IFACE,
                ms,
                &*self.ev,
                "the speaker (our firmware)",
            )
            .await?
            .ok_or_else(lost)?;
            self.conn = Some(Conn::Usb(Mcu::new(d, self.ev.clone(), false).await?));
            return Ok(());
        }
        let t0 = crate::now_ms();
        loop {
            if let Some(c) = self.open().await {
                self.conn = Some(c);
                return Ok(());
            }
            if self.ev.cancelled() {
                return Err(Error::Cancelled);
            }
            if self.late(t0, ms as f64) {
                return Err(lost());
            }
            self.ev.wait("the speaker answering again", ((crate::now_ms() - t0) / 1000.0) as u64);
            crate::sleep(3000).await;
        }
    }

    /// The speaker where a plan can be made: connected, its module up (or stopped where it stops: BL2, B&W's
    /// software), the State record of this start read.
    async fn settle(&mut self) -> Result<(Seen, Facts)> {
        let t0 = crate::now_ms();
        let (mut off, mut ready) = (None::<f64>, None::<f64>);
        loop {
            if self.ev.cancelled() {
                return Err(Error::Cancelled);
            }
            if self.conn.is_none() {
                self.back("the last step", 120_000).await?;
            }
            let no_dfu = self.no_dfu;
            let conn = self.conn.as_mut().expect("just opened");
            self.slow = on!(&*conn, m => m.slow()) as f64;
            let seen = match on!(conn, m => see(m, no_dfu).await) {
                Ok(s) => Some(s),
                Err(e) if gone(&e) && !self.late(t0, 240_000.0) => {
                    self.conn = None;
                    None
                }
                Err(Error::Mcu(spec::Err::Busy, _)) => None, // the MCU busy with the module's power: again
                Err(e) => return Err(e),
            };
            let now = crate::now_ms();
            if let Some(seen) = seen {
                let st = seen.info.mod_state;
                // the State record comes a moment after ready; a system from before it has none
                let fresh = seen.state.as_ref().is_some_and(|s| s.os == seen.info.mod_os);
                let wait_state = st == ModState::Ready && !fresh && !self.late(*ready.get_or_insert(now), 20_000.0);
                if !wait_state && let Some(f) = facts(&seen, self.releases) {
                    return Ok((seen, f));
                }
                if st == ModState::Mismatch {
                    return Err(Error::Failed(format!(
                        "the module's software speaks link protocol {}, the main board's firmware {}: they are from \
                         different releases, and an install from the bootloader puts both on (`zd1 install`, the \
                         page's Install)",
                        seen.info.mod_proto, seen.info.link_proto
                    )));
                }
                if st != ModState::Off {
                    off = None;
                } else if self.late(*off.get_or_insert(now), 30_000.0) {
                    return Err(Error::Failed(
                        "the module is off (the main board gave up on it, or it was switched off): start it, then \
                         update again"
                            .into(),
                    ));
                }
            }
            if self.late(t0, 240_000.0) {
                return Err(Error::Timeout(
                    "the module didn't settle within 4 minutes: its log says where it is".into(),
                ));
            }
            self.ev.wait("the module starting", ((now - t0) / 1000.0) as u64);
            self.pause(2000).await;
        }
    }

    /// A release's image, fetched and checked against the index's SHA-256.
    async fn image(&self, img: &Option<Image>, what: &str) -> Result<(Image, Vec<u8>)> {
        let img = img.clone().ok_or_else(|| Error::Failed(format!("the release has no {what}")))?;
        self.ev.step(&format!("{what}: {}", img.file));
        let data = self.host.image(&img).await?;
        if !img.sha256.is_empty() && !crate::hex(&crate::sha256(&data)).eq_ignore_ascii_case(&img.sha256) {
            return Err(Error::Failed(format!("{}: not the file the release lists (its SHA-256 differs)", img.file)));
        }
        Ok((img, data))
    }

    /// One route, with the flow that does it.
    async fn route(&mut self, st: &Step, seen: &Seen) -> Result<Go> {
        let (host, ev) = (self.host, self.ev.clone());
        let rel = &self.releases[0];
        let eth = || {
            let ip = seen.state.as_ref().map(|s| s.eth_ip.as_str()).filter(|a| !a.is_empty());
            ip.map(|a| host.updater_at(a)).ok_or_else(|| {
                Error::Failed("the module has no address on its Ethernet: the updater is reached there".into())
            })
        };
        match st.route {
            Route::SystemUsb => {
                let (img, data) = self.image(&rel.system, "the module's system").await?;
                match update::system(self.usb()?, &data, &update::Options::default()).await? {
                    Outcome::FellBack { slot, now } => return Err(fell_back(slot, now)),
                    Outcome::Running(s) | Outcome::Installed(s) => {
                        self.done.push(format!("system {} in slot {s}", img.version))
                    }
                }
            }
            // the hold after the system is written and before its slot starts: the main board takes the app at that
            // start's ready (mcu/src/mcufw.c, module/os/apps/zd1-linkd)
            Route::SystemFollow => {
                let (img, data) = self.image(&rel.system, "the module's system").await?;
                let want = rel.mcu.as_ref().map(|m| m.version.clone()).unwrap_or_default();
                let m = self.usb()?;
                let o = update::system(m, &data, &update::Options { start: false, ..Default::default() }).await?;
                let (Outcome::Installed(slot) | Outcome::Running(slot) | Outcome::FellBack { slot, .. }) = o;
                let held = hold(m, HoldFor::App).await?;
                let verdict = match self.start_following(slot, held).await? {
                    Some(Outcome::FellBack { slot, now }) => return Err(fell_back(slot, now)),
                    Some(_) => true,
                    // allowed, the main board left at the slot's ready before the verdict was read: the good slot
                    // says it once the main board is back (on a connection of its own: this one has gone with it)
                    None => {
                        self.conn = None;
                        false
                    }
                };
                self.done.push(format!("system {} in slot {slot}", img.version));
                if !held {
                    return Ok(Go::Stop(self.kept(&seen.info.fw)));
                }
                let i = self.main_board(&want).await?.ok_or_else(|| self.not_handed(&seen.info.fw, &want))?;
                if !verdict {
                    let good = on!(self.conn.as_mut().expect("back"), m => m.call(&msg::BootState).await)?.good;
                    if good != slot {
                        return Err(Error::Failed(format!(
                            "the main board runs {}, but the system in slot {slot} didn't come up: the module is \
                             back on slot {good}",
                            i.fw
                        )));
                    }
                }
                self.done.push(format!("main board {}", i.fw));
                self.module_up().await?;
            }
            // the hold, then a ready for the module to ask at (it asks at each one; the main board takes it only
            // allowed)
            Route::Follow => {
                let want = rel.mcu.as_ref().map(|m| m.version.clone()).unwrap_or_default();
                let m = self.usb()?;
                if !hold(m, HoldFor::App).await? {
                    return Ok(Go::Stop(self.kept(&seen.info.fw)));
                }
                m.call(&msg::Module { op: ModOp::Restart, timeout_s: 0 }).await?;
                let i = self.main_board(&want).await?.ok_or_else(|| self.not_handed(&seen.info.fw, &want))?;
                self.done.push(format!("main board {}", i.fw));
                self.module_up().await?;
            }
            // the speaker checks the signature and asks for the hold itself, which allows the main board the firmware
            // the system brings too (docs/protocol/net.md)
            Route::SystemNet => {
                let (img, data) = self.image(&rel.signed, "the module's system, signed").await?;
                let Some(Conn::Net(m)) = self.conn.take() else {
                    return Err(Error::Failed("over the network only".into()));
                };
                let again = async || host.net(None, ev.clone()).await;
                let (o, m) = update::system_over_network(m, &data, again).await?;
                self.conn = Some(Conn::Net(m));
                match o {
                    Outcome::FellBack { slot, now } => return Err(fell_back(slot, now)),
                    Outcome::Running(s) | Outcome::Installed(s) => {
                        self.done.push(format!("system {} in slot {s}", img.version))
                    }
                }
                if st.mcu {
                    // at the new slot's ready the module asks the main board, which leaves for about a minute: the
                    // next route waits for it here
                    let want = rel.mcu.as_ref().map(|m| m.version.clone()).unwrap_or_default();
                    match self.main_board(&want).await? {
                        Some(i) => self.done.push(format!("main board {}", i.fw)),
                        None => {
                            ev.step(&format!("the main board kept {}: the module didn't hand it {want}", seen.info.fw))
                        }
                    }
                    self.module_up().await?;
                }
            }
            Route::Rescue => {
                match on!(self.conn.as_mut().expect("settled"), m => install::system_from_rescue(m).await)? {
                    Outcome::FellBack { slot, now } => return Err(fell_back(slot, now)),
                    Outcome::Running(s) | Outcome::Installed(s) => {
                        self.done.push(format!("system {} in slot {s}", os_of(&seen.info.mod_os).0))
                    }
                }
            }
            Route::Dfu => {
                let (img, data) = self.image(&rel.mcu, "the main board's firmware").await?;
                let mcu = McuImage::parse(&img.file, &data)?;
                let m = self.take_usb()?; // it asks for DFU and leaves USB: this connection ends
                let r = flash::firmware(host.bus(), Some(m), &mcu, ev, async |b| host.keep(b).await).await?;
                if !r.matches {
                    return Err(Error::Failed(format!(
                        "the main board runs {}, not the {} just written",
                        r.fw, img.version
                    )));
                }
                self.done.push(format!("main board {}", r.fw));
            }
            Route::Relay => {
                let (img, data) = self.image(&rel.bcd, "the module's boot image").await?;
                let m = self.take_usb()?; // through the bootloader: this connection ends
                let d = install::boot_image(host.bus(), Some(m), &data, ev).await?;
                match d.outcome {
                    Outcome::FellBack { slot, now } => {
                        return Err(Error::Failed(format!(
                            "the boot image went on, but its system in slot {slot} didn't come up: the module is back \
                             on slot {now}"
                        )));
                    }
                    Outcome::Running(s) | Outcome::Installed(s) => self.done.push(format!(
                        "boot image {}, system {} in slot {s}",
                        img.version,
                        os_of(&d.info.mod_os).0
                    )),
                }
            }
            Route::Install => {
                let (bcd, bcd_data) = self.image(&rel.bcd, "the module's boot image").await?;
                let (img, data) = self.image(&rel.mcu, "the main board's firmware").await?;
                let mcu = McuImage::parse(&img.file, &data)?;
                drop(self.take_usb()?); // the install opens it again, to ask for the bootloader
                // the boot image's rescue is the system
                let images = install::Images { bcd: Some(&bcd_data), mcu: &mcu, system: None };
                let r = install::install(host.bus(), &images, ev, async |b| host.keep(b).await).await?;
                self.done.push(format!(
                    "boot image {}, main board {}, system {} in slot {}",
                    bcd.version, r.firmware.fw, r.os, r.slot
                ));
            }
            Route::Updater => {
                let (img, data) =
                    self.image(&fw_for(rel, seen).cloned(), "this model's file for B&W's updater").await?;
                let name = img.file.rsplit('/').next().unwrap_or("zd1l.fw").to_string();
                let want = rel.system.as_ref().map(|s| s.version.clone());
                if let Go::Stop(why) = self.bl2(true, &eth()?, &data, &name, want.as_deref()).await? {
                    return Ok(Go::Stop(why));
                }
                self.done.push(format!("the release's file through its updater (main board {})", img.version));
            }
            Route::Bl2Web => {
                let (img, data) = self.image(&rel.bcd, "the module's boot image").await?;
                let name = img.file.rsplit('/').next().unwrap_or("os.bcd").to_string();
                let want = rel.system.as_ref().map(|s| s.version.clone());
                if let Go::Stop(why) = self.bl2(false, &eth()?, &data, &name, want.as_deref()).await? {
                    return Ok(Go::Stop(why));
                }
                self.done.push(format!("boot image {} through its updater", img.version));
            }
            Route::KeyHold => {
                return Ok(Go::Stop(format!("By hand: {}.", Route::KeyHold.def().says)));
            }
        }
        Ok(Go::On)
    }

    /// A slot started once (`Boot` TRY with restart) whose ready may take the main board away: allowed (`held`), it
    /// leaves for its bootloader right then, and a connection that has gone, or answers nothing for 15 s, is that and
    /// no reason to wait out the trial. The verdict, or None when the main board left before it was read.
    async fn start_following(&mut self, slot: spec::Slot, held: bool) -> Result<Option<Outcome>> {
        let m = self.usb()?;
        let (ev, slow) = (m.events().clone(), m.slow() as f64);
        ev.step(&format!("starting slot {slot} once"));
        m.call(&msg::Boot { op: BootOp::Try, slot, restart: true }).await?;
        let (t0, mut silent) = (crate::now_ms(), None::<f64>);
        while crate::now_ms() - t0 < 300_000.0 * slow {
            m.sleep(1000).await;
            let now = crate::now_ms();
            ev.wait(&format!("slot {slot} starting"), ((now - t0) / 1000.0) as u64);
            match update::trial(m, slot).await {
                Ok(Some(o)) => {
                    ev.step(&match o {
                        Outcome::FellBack { slot, now } => format!("slot {slot} didn't get ready: back on slot {now}"),
                        _ => format!("slot {slot} is up and the good slot now ({:.0} s)", (now - t0) / 1000.0),
                    });
                    return Ok(Some(o));
                }
                Ok(None) => silent = None,
                Err(e) if held && (e.code() == "GONE" || now - *silent.get_or_insert(now) > 15_000.0 * slow) => {
                    ev.step("the main board left for its bootloader at the slot's ready");
                    return Ok(None);
                }
                Err(_) => {} // the MCU busy with the module's power: asked again
            }
        }
        Err(Error::Timeout(format!("slot {slot}: no verdict in 300 s")))
    }

    /// Nobody held ON/OFF for the main board's firmware: what the run ends with.
    fn kept(&self, fw: &str) -> String {
        format!("The main board kept {fw} (ON/OFF wasn't held): update again for the rest.")
    }

    fn not_handed(&self, fw: &str, want: &str) -> Error {
        Error::Failed(format!(
            "the main board still runs {fw}: the module didn't hand it {want}. The log says why (its [zd1-linkd] and \
             [mcufw] lines)"
        ))
    }

    /// The main board taking the app the module's system carries, allowed: it leaves for its bootloader, which powers
    /// the module and takes the app over SPI (about 45 s, its light blinking white), and comes back running `want`.
    /// Its Info once it does; None if it never left within 3 minutes (the module didn't ask, or wasn't allowed); an
    /// error if it left and isn't back with `want` in 5.
    async fn main_board(&mut self, want: &str) -> Result<Option<msg::InfoReply>> {
        let t0 = crate::now_ms();
        let mut left = self.conn.is_none();
        while !self.late(t0, 300_000.0) {
            if self.ev.cancelled() {
                return Err(Error::Cancelled);
            }
            self.ev.wait(
                if left {
                    "the main board takes its firmware from the module"
                } else {
                    "the module asks the main board to take it"
                },
                ((crate::now_ms() - t0) / 1000.0) as u64,
            );
            self.pause(2000).await;
            let Some(conn) = self.conn.as_mut() else {
                self.conn = self.open().await; // back once its bootloader started the app
                continue;
            };
            match on!(conn, m => m.call(&msg::Info).await) {
                Ok(i) if i.fw == want => {
                    self.ev.step(&format!("the main board runs {} ({:.0} s)", i.fw, (crate::now_ms() - t0) / 1000.0));
                    return Ok(Some(i));
                }
                Ok(_) if !left && self.late(t0, 180_000.0) => return Ok(None),
                Ok(_) | Err(Error::Mcu(spec::Err::Busy, _)) => {}
                Err(e) if gone(&e) => {
                    self.conn = None;
                    left = true;
                }
                Err(e) => return Err(e),
            }
        }
        Err(Error::Timeout(format!(
            "the main board didn't come back with {want} in 5 minutes. If its light is steady again, connect again; if \
             it stays white, B&W's updater has the way back (ON/OFF held while plugging it in, then the release's \
             file by its address)"
        )))
    }

    /// The module up as our OS again after the main board took its app, and a moment more: at that ready the system
    /// removes the copy it staged (which an old rescue would serve B&W's bootloader). 2 minutes at most.
    async fn module_up(&mut self) -> Result<()> {
        let t0 = crate::now_ms();
        while !self.late(t0, 120_000.0) {
            if self.conn.is_none() {
                self.conn = self.open().await;
            }
            if let Some(conn) = self.conn.as_mut() {
                match on!(conn, m => m.call(&msg::Info).await) {
                    Ok(i) if i.mod_state == ModState::Ready => {
                        self.pause(5000).await;
                        return Ok(());
                    }
                    Ok(_) | Err(Error::Mcu(spec::Err::Busy, _)) => {}
                    Err(e) if gone(&e) => self.conn = None,
                    Err(e) => return Err(e),
                }
            }
            self.ev.wait("the module starting", ((crate::now_ms() - t0) / 1000.0) as u64);
            self.pause(2000).await;
        }
        Err(Error::Timeout("the module didn't come up within 2 minutes: its log says where it is".into()))
    }

    /// BL2's web updater from our firmware ([`through_bl2`]): a model's with B&W's "Net HBL" (`hbl`: the main board into
    /// B&W's bootloader, a `.fw` for both chips) or the Zeppelin Air's (the module into BL2, a `.bcd`).
    async fn bl2(&mut self, hbl: bool, addr: &str, data: &[u8], name: &str, want: Option<&str>) -> Result<Go> {
        let ev = self.ev.clone();
        let conn = self.conn.as_mut().ok_or_else(|| Error::Device("the speaker isn't connected".into()))?;
        if !on!(conn, m => hold(m, HoldFor::Bl2Web).await)? {
            return Ok(Go::Stop("ON/OFF wasn't held: the updater didn't start, nothing changed.".into()));
        }
        // a Lightning model's main board is in B&W's bootloader now, off USB and the network; a Zeppelin Air's module
        // is in BL2, off the network, its main board still on USB
        if hbl || self.net {
            self.conn = None;
        }
        self.updater_at(addr, hbl).await?;
        ev.step(&format!("the updater answers at {addr}: {name} goes to it"));
        let http = self.host.http(addr, 0);
        if bl2web::upload(&http, hbl, data, name).await? {
            ev.step("taken and confirmed: the updater writes it");
            bl2web::burn(&http, hbl, |p| {
                let part = match p.part.as_str() {
                    "1" => "the main board's firmware",
                    "2" => "the module's software",
                    _ => "the boot image",
                };
                ev.step(&format!("writing {part}{}", p.percent.map_or(String::new(), |n| format!(": {n} %"))));
                if let Some(n) = p.percent {
                    // a Lightning model's two parts: one bar for both
                    let before = if p.part == "2" { 100 } else { 0 };
                    ev.progress("write", (before + n) as u64, if hbl { 200 } else { 100 });
                }
            })
            .await?;
            ev.step("written: the speaker starts it");
        } else {
            ev.step("sent: the updater installs it now, its answers can't be read from here");
        }
        if self.conn.is_none() && hbl {
            self.back("its updater", 900_000).await?;
        }
        self.module_back(want).await?;
        Ok(Go::On)
    }

    /// The updater answering at `addr` after the hold (about a minute: the module starts again, then reboots into
    /// BL2). Where its answers can be read, by what it says; where they can't (a browser), something answers there
    /// that isn't our software, twice 5 s apart.
    async fn updater_at(&mut self, addr: &str, hbl: bool) -> Result<()> {
        let http = self.host.http(addr, 4000);
        let (t0, mut blind) = (crate::now_ms(), 0);
        while !self.late(t0, 240_000.0) {
            if self.ev.cancelled() {
                return Err(Error::Cancelled);
            }
            self.ev
                .wait(&format!("the speaker's updater coming up at {addr}"), ((crate::now_ms() - t0) / 1000.0) as u64);
            crate::sleep(5000).await;
            match bl2web::look(&http).await {
                Ok(Bl2::Zd1l { .. }) if hbl => return Ok(()),
                Ok(Bl2::Zd1) if !hbl => return Ok(()),
                Ok(Bl2::Blind) if self.host.net(Some(addr), Rc::new(crate::Quiet)).await.is_err() => {
                    blind += 1;
                    if blind >= 2 {
                        return Ok(());
                    }
                }
                _ => blind = 0,
            }
        }
        Err(Error::Timeout(format!(
            "the speaker's updater didn't answer at {addr} within 4 minutes. A Lightning model whose light is white \
             runs it under another address (the router's list has it): the release's file goes to it by that address. \
             Else unplug the speaker's power and plug it in again: it starts what it had (a Zeppelin Air does by \
             itself after 20 minutes)"
        )))
    }

    /// The module back as our OS from a slot (with `want`, when that is known) after BL2's web updater wrote a boot
    /// image: the new rescue may answer for a moment before the main board starts the module again, and installs
    /// itself into a slot first when none holds its system. 15 minutes at most.
    async fn module_back(&mut self, want: Option<&str>) -> Result<()> {
        let t0 = crate::now_ms();
        while !self.late(t0, 900_000.0) {
            if self.ev.cancelled() {
                return Err(Error::Cancelled);
            }
            self.ev.wait("the speaker starting the new boot image", ((crate::now_ms() - t0) / 1000.0) as u64);
            self.pause(4000).await;
            let Some(conn) = self.conn.as_mut() else {
                self.conn = self.open().await; // over the network: once our software answers again
                continue;
            };
            match on!(conn, m => m.call(&msg::Info).await) {
                Ok(i) => {
                    let (version, kind) = os_of(&i.mod_os);
                    if i.mod_state == ModState::Ready && kind != "rescue" && want.is_none_or(|w| w == version) {
                        self.ev.step(&format!("the module runs {}", i.mod_os));
                        return Ok(());
                    }
                }
                Err(Error::Mcu(spec::Err::Busy, _)) => {}
                Err(e) if gone(&e) => self.conn = None,
                Err(e) => return Err(e),
            }
        }
        Err(Error::Timeout(
            "the module didn't come back on a system from a slot within 15 minutes: the speaker's diagnostics say \
             where it is (with nothing written, a Zeppelin Air's main board starts what it had after 20 minutes)"
                .into(),
        ))
    }
}

/// The parts a step was to bring, in words.
fn brings(st: &Step) -> String {
    let parts: Vec<&str> =
        [(st.boot, "the boot image"), (st.system, "the system"), (st.mcu, "the main board's firmware")]
            .iter()
            .filter_map(|&(b, what)| b.then_some(what))
            .collect();
    match parts.as_slice() {
        [] => "the module is".into(),
        [one] => format!("{one} is"),
        [first @ .., last] => format!("{} and {last} are", first.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{Typed, Val, decode, encode};

    fn image(file: &str, version: &str) -> Option<Image> {
        Some(Image { file: file.into(), version: version.into(), ..Default::default() })
    }

    /// Releases newest first: 0.6.0, 0.5.1, 0.5.0, each with its own system and main board firmware; the boot image
    /// changes at 0.6.0.
    fn list() -> Vec<Release> {
        let rel = |v: &str, sys: &str, mcu: &str, boot: &str| Release {
            version: v.into(),
            system: image("system.cpio.gz", sys),
            signed: image("system.signed", sys),
            bcd: image("os.bcd", boot),
            mcu: image("zd1.hex", mcu),
            fw: [("zd1l".to_string(), Image { boot: boot.into(), ..image("zd1l.fw", mcu).unwrap() })].into(),
        };
        vec![rel("0.6.0", "s60", "m60", "b60"), rel("0.5.1", "s51", "m51", "b50"), rel("0.5.0", "s50", "m50", "b50")]
    }

    fn typed<T: Typed>(fields: &[(&'static str, Val)]) -> T {
        T::from_msg(&decode(&encode(T::NAME, fields).unwrap()).unwrap())
    }

    /// A speaker on our OS from a slot: its model, system and main board firmware, the boot image it started from.
    fn seen(model: Model, os: &str, fw: &str, boot: &str, eth: bool) -> Seen {
        let mod_os = format!("zd1-os {os} full");
        let info: msg::InfoReply = typed(&[
            ("fw", Val::from(fw.to_string())),
            ("mod_state", Val::N(ModState::Ready.value() as u32)),
            ("mod_os", Val::from(mod_os.clone())),
            ("model", Val::N(model.value() as u32)),
        ]);
        let state: msg::State = typed(&[
            ("os", Val::from(mod_os)),
            ("boot", Val::from(boot.to_string())),
            ("eth_link", Val::B(eth)),
            ("eth_ip", Val::from(if eth { "192.0.2.20" } else { "" }.to_string())),
        ]);
        Seen { info, state: Some(state), net: false, allow: true, hold: true, bl2_updater: true, no_dfu: false }
    }

    #[test]
    fn the_index_reads() {
        let l = releases(
            r#"{"releases":[{"version":"0.6.0","date":"2026-11-27","system":{"file":"system-0.6.0.cpio.gz",
            "version":"abc1234","sha256":"00ff"},"fw":{"file":"zd1l-0.6.0.fw","version":"m60","boot":"b60"}},
            {"version":"0.5.1"}]}"#,
        )
        .unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(
            l[0].system,
            Some(Image { sha256: "00ff".into(), ..image("system-0.6.0.cpio.gz", "abc1234").unwrap() })
        );
        // one `.fw` alone is the Lightning model's (an index from before they went by model), or the model it says
        assert_eq!(l[0].fw["zd1l"].boot, "b60");
        assert!(l[0].mcu.is_none() && l[1].system.is_none() && l[1].fw.is_empty());
        assert!(releases("{}").is_err());
        let l = releases(
            r#"{"releases":[{"version":"0.7.0","fw":{"zd1l":{"file":"zd1l-0.7.0.fw","version":"m70","boot":"b70"},
            "a7":{"file":"a7-0.7.0.fw","version":"m70","boot":"b7a"}}},
            {"version":"0.6.1","fw":{"file":"a7-0.6.1.fw","model":"a7","version":"m61"}}]}"#,
        )
        .unwrap();
        assert_eq!((l[0].fw["zd1l"].file.as_str(), l[0].fw["a7"].boot.as_str()), ("zd1l-0.7.0.fw", "b7a"));
        assert_eq!(l[1].fw.keys().collect::<Vec<_>>(), ["a7"]);
    }

    #[test]
    fn what_is_behind() {
        let l = list();
        // on the release: nothing
        let f = facts(&seen(Model::Zd1, "s60", "m60", "b60", false), &l).unwrap();
        assert!(!f.boot && !f.system && !f.mcu && !f.staged && f.model == plan::Model::Dfu);
        // one release back: the system, the main board and the boot image
        let f = facts(&seen(Model::Zd1, "s51", "m51", "b50", true), &l).unwrap();
        assert!(f.boot && f.system && f.mcu && f.ethernet && f.link == plan::Link::Usb);
        // a system the list doesn't have (a build of one's own): behind, with an app staged for all the plan knows
        let f = facts(&seen(Model::Zd1, "mine", "m60", "b60", false), &l).unwrap();
        assert!(f.system && !f.mcu && !f.boot && f.staged);
        // the State record of another start, or none: the boot image isn't judged, and there is no Ethernet to count on
        let mut s = seen(Model::Zd1, "s51", "m51", "b50", true);
        s.state.as_mut().unwrap().os = "zd1-os s50 full".into();
        let f = facts(&s, &l).unwrap();
        assert!(!f.boot && !f.ethernet && f.system);
        // no release, or a module that starts: nothing to plan from
        assert!(facts(&s, &[]).is_none());
        s.info.mod_state = ModState::Booting;
        assert!(facts(&s, &l).is_none());
    }

    #[test]
    fn an_app_staged_on_the_module() {
        let l = list();
        // 0.5.1 with its own main board firmware: its system removed the copy
        assert!(!facts(&seen(Model::Zd1l, "s51", "m51", "b50", true), &l).unwrap().staged);
        // 0.5.1 with another firmware on the main board: staged until the main board runs it
        assert!(facts(&seen(Model::Zd1l, "s51", "m50", "b50", true), &l).unwrap().staged);
        // 0.5.0 kept its copy whatever the main board runs (jurajs5's): the system and the main board from the module
        // first, then the updater
        let o = outlook(&seen(Model::Zd1l, "s50", "m50", "b50", true), &l).unwrap();
        assert!(o.facts.staged && o.behind());
        let routes: Vec<Route> = o.plan.steps.iter().map(|s| s.route).collect();
        assert_eq!(routes, [Route::SystemFollow, Route::Updater]);
        // a Lightning model on 0.5.1: its updater alone
        let o = outlook(&seen(Model::Zd1l, "s51", "m51", "b50", true), &l).unwrap();
        assert_eq!(o.plan.steps.iter().map(|s| s.route).collect::<Vec<_>>(), [Route::Updater]);
    }

    #[test]
    fn the_model_and_the_module() {
        let l = list();
        // a firmware too old to say its model that refused DFU, an A7: the module's way
        let mut s = seen(Model::Unknown, "s51", "m51", "b50", false);
        assert_eq!(facts(&s, &l).unwrap().model, plan::Model::Dfu);
        s.no_dfu = true;
        assert_eq!(facts(&s, &l).unwrap().model, plan::Model::Hbl);
        assert_eq!(facts(&seen(Model::A7, "s51", "m51", "b50", false), &l).unwrap().model, plan::Model::Hbl);
        // the rescue of the release with no system in a slot: it installs itself
        let mut s = seen(Model::Zd1, "s60", "m60", "b60", false);
        s.info.mod_os = "zd1-os s60 rescue".into();
        s.state.as_mut().unwrap().os = s.info.mod_os.clone();
        let o = outlook(&s, &l).unwrap();
        assert!(o.facts.module == Module::Rescue && o.facts.rescue_is_release && o.facts.system && o.behind());
        assert_eq!(o.plan.steps.iter().map(|s| s.route).collect::<Vec<_>>(), [Route::Rescue]);
        // BL2 with no boot image, B&W's software: the boot image counts as behind
        s.info.mod_state = ModState::Bl2;
        let f = facts(&s, &l).unwrap();
        assert!(f.module == Module::Bl2 && f.boot && f.system && !f.ethernet);
        s.info.mod_state = ModState::Stock;
        assert_eq!(facts(&s, &l).unwrap().module, Module::Stock);
        // a release with the `.fw` alone: a Lightning model's main board is judged by the firmware in it
        let mut l3 = list();
        l3[0].mcu = None;
        assert!(facts(&seen(Model::Zd1l, "s60", "m51", "b60", true), &l3).unwrap().mcu);
        assert!(!facts(&seen(Model::Zd1l, "s60", "m60", "b60", true), &l3).unwrap().mcu);
        assert!(!facts(&seen(Model::Zd1, "s60", "m51", "b60", true), &l3).unwrap().mcu);
        // an A7 takes the A7's file, never the Lightning model's: without one its boot image is left, and no route
        // (nor the key-hold) is offered a file its updater would refuse
        let a7 = seen(Model::A7, "s51", "m51", "b50", true);
        let o = outlook(&a7, &l).unwrap();
        assert!(!o.facts.has.fw && o.facts.boot && o.facts.system && o.facts.mcu);
        assert_eq!(o.plan.steps.iter().map(|s| s.route).collect::<Vec<_>>(), [Route::SystemFollow]);
        assert_eq!((o.left.boot, o.left.how), (true, plan::How::Nothing));
        let mut l4 = list();
        l4[0].fw.insert("a7".into(), Image { boot: "b6a".into(), ..image("a7.fw", "m60").unwrap() });
        let o = outlook(&a7, &l4).unwrap();
        assert!(o.facts.has.fw && o.facts.boot);
        assert_eq!(fw_for(&l4[0], &a7).unwrap().file, "a7.fw");
        assert_eq!(o.plan.steps.iter().map(|s| s.route).collect::<Vec<_>>(), [Route::Updater]);
        assert_eq!(fw_for(&l4[0], &seen(Model::Zd1l, "s51", "m51", "b50", true)).unwrap().file, "zd1l.fw");
        // a Lightning model's boot image is judged by the one in its `.fw`
        let mut l2 = list();
        l2[0].fw.get_mut("zd1l").unwrap().boot = "b61".into();
        assert!(facts(&seen(Model::Zd1l, "s60", "m60", "b60", true), &l2).unwrap().boot);
        assert!(!facts(&seen(Model::Zd1, "s60", "m60", "b60", true), &l2).unwrap().boot);
    }
}
