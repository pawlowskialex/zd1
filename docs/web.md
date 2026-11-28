# The web page: installer and configurator

`host/web` is the speaker for anyone with a browser and a USB cable, or on the speaker's network once it runs our
software: install, update, restore, and the settings.
`zd1` (`host/cli`) is the same flows from a terminal; both are `host/core` (`docs/module/updater.md` has the flows'
mechanics and measurements). This page says what the page does now, what it is to become, and the rules that keep a
speaker in a state the tools understand. Tags: `docs/README.md`.

## Now
`host/core` compiled to WebAssembly over WebUSB (nusb's browser backend), and a static page (`www/`, plain JavaScript,
no framework). `nix build .#web` is the page as a directory. It is hosted at https://pawlowskialex.github.io/zd1/ with the
releases' images (below, Releases); `python3 tools/zeppelin web` serves it on localhost with this checkout's built
images offered under `images/` instead (`index.json` names them). The three views below are built:
- **Not connected**, three panels. Connect: over USB (the chooser filters on our firmware 03EB:2FE0 and the DFU
  bootloader 03EB:2FF8; nothing picked or nothing there: a notice and Help's USB list open), or over the network: the
  speakers this browser paired with, by address and their last name (`js/speakers.js`), and those announcing
  themselves where the host can look (zd1-app: mDNS, below), a click each; or an address (`docs/protocol/net.md`: the
  browser's Local Network Access, pairing with ON/OFF held the first time; `Speaker.connectNet`), how that works folded
  away. Install, for a speaker
  on B&W's software, the two models side by side (the choice cards), each with its steps and its action: the
  Zeppelin Air into its bootloader (the key-hold) and Connect, the page installing from there; the Lightning model
  through its BL2's web updater over Ethernet (`zd1l.js`: its address and Install, offered when a release has its
  `.fw`; an alpha until this image has run on a real one: the card says so, and Install waits for a tick that the
  person will try one; B&W's own `.fw` from a file, the way back, any time; where BL2's answers can be read, zd1-app,
  what answers at the address before anything is sent, Find it, and the write followed to its end:
  `docs/protocol/net.md`); the release it installs named above them. Help: a speaker that isn't listed (cable, browsers, WinUSB on
  Windows for B&W's bootloader, the Linux udev rule), a stopped update, what its light says, the way back to B&W's
  software for each model.
- **Over the network** the app view is the same, less what is USB's (the MCU's firmware, the boot image, the console,
  the debug services, the gate, the amp's lock, the slots' way back: hidden, `body.net .usb-only`), plus the paired
  clients (Advanced) with Forget; the update installs the release's signed system (`system-VERSION.signed`) and the
  connection comes back by itself; a network change connects again to keep it (`reachAgain`). [EMU 2026-11-19: the
  page's WebAssembly over node's WebSocket, `host/web/test/net.mjs`; not yet in a browser.]
- **Bootloader**: a headline from the boot log, and the one primary action under it: no boot of ours logged ("Ready
  for our firmware"), the install's three steps and **Install** the latest release (`Bootloader.install`: host/core's
  `install`, the `.bcd` when the release has one); ours ran, **Start**; ours stopped early, **Repair** (the release's
  MCU firmware again). Then the facts it was decided from (the last boot, the module), the backups this browser kept
  when there are any (restore, download, delete), **Roll back to B&W's software** (`Bootloader.rollback`, the stock
  `.bcd` and MCU image as files), and Advanced (start, an MCU file).
- **Running**: what people reach for first. The top bar links to its panels. On top, under the speaker's drawing and
  name: Playing (the sources, volume, bass, the amp's sentence). A banner when a release is newer than what runs,
  naming what it updates (the main board's firmware, the module's system, its boot image, each with where it
  stands), with its notes and one **Update** that brings the speaker to it: host/core's `upgrade` (`Speaker.plan`
  for the banner, `Speaker.upgrade` for the run; `zd1 upgrade` is the same code from a terminal). What the speaker
  says (`upgrade::see`: its Info, the State record, the requests its firmware has) and the releases' index make the
  plan's facts (`upgrade::facts`): which parts are behind (the boot image by the State record's `boot` against the
  `.bcd`'s `zd1.boot=`, a Lightning model's or an A7's against the one in its own `.fw` (`upgrade::fw_for`: a release's `fw` by model, `fw.zd1l`, `fw.a7`, or one alone as the Lightning model's); the system; the main board), the model and
  the link, what the main board's firmware can do (`Hold`; `Allow`, `Bl2Updater` before it), Ethernet, an MCU app
  staged on the module (a system before 0.5.1 keeps it; a rescue before 0.5.1 serves it to B&W's bootloader instead
  of starting BL2); the module not judged while it starts. The plan (`host/core/src/plan.rs`) is a shortest path over
  that state. The routes are one table (`plan::ROUTES`: name, time, holds, the sentence a person reads), each with
  its precondition and the parts it brings: the system over USB; the system then the hold then its slot's start, at
  whose ready the main board takes the app it carries from the module (a Lightning model; a ZD1 through its
  preloader); the hold and a module restart for that; the signed system over the network, whose hold allows the main
  board the same; the rescue into a slot; DFU (a backup first); the relay (BL2's XModem inside it when the relay
  stops with the module in BL2); `install` (the relay and DFU in one visit); BL2's web updater from our firmware on
  the module's Ethernet (`Hold` BL2WEB): a Lightning model's takes `zd1l-V.fw` (both chips), a Zeppelin Air's
  `os-V.bcd` (the module alone, and only over the network: over USB the relay brings the same with no hold and every
  step read); the key-hold, by hand. A route that brings the system as the boot image's rescue doesn't copy it again
  into a slot that holds those bytes. The run is a closed loop (`upgrade::run`): the first route of the plan, the
  speaker read again, planned again, until nothing is left that a route brings; a route that ran and is planned
  again didn't bring what the plan counted on, and the run ends there saying so; a hold nobody gave ends it with
  what was done; a main board too old to say its model that refuses DFU is planned again the module's way. Routes
  done by hand are never run: the run says what it leaves and how (over USB; by hand). The same banner picks
  up an install that stopped: the module on its rescue, in BL2 with no image, or on B&W's software. Then
  Network (the Wi-Fi and Ethernet as sentences from the State record with the plain reason when it failed, the name,
  the known networks in their order with Prefer and Forget, Add a network from a scan or by hand, the radio's limits,
  each interface's addresses), Receivers (a row each: on/off, its status, its options: AirPlay's PIN and pairings,
  Spotify's bitrate, Snapcast's server from the servers found or by hand, its latency, a link to the snapserver's
  web page), Behaviour (USB auto-switch, the amp's lock and idle time, the volume cap), Software (both versions, the
  slots and what each holds, the latest release and its verdict, earlier releases, back to the other slot when it
  holds a system, restore the MCU firmware from the last backup kept, files), Diagnostics (save a report: versions,
  state, diagnostics, the log in one file), Advanced (the debug services, the gate, settings export and import, reset; the module's
  console: open while unfolded, a line at a time and Ctrl-C, into BL2 through BL1's menu (`Module ESC`), the module
  restarted [HW 2026-11-02; `host/web/test/emu.mjs` opens it, sends a line, reads the answer]).
One job strip (sticky) carries every long flow: its phases, progress, a stop where the flow allows it, the outcome,
and on a lost connection what to do. Outcomes and errors are notices in the page, never `alert()`; the press dialog
says what the speaker waits for (host/core's `Confirm`: a press for the gate; ON/OFF held 5 s, past the standby at
2 s, until the LED flashes green, for a pairing (purple) or a network update (amber)) and can be given up. An MCU install keeps its backup twice (host/core's tar, as `zd1` writes it): a download, and a copy in the browser
(IndexedDB); the flash waits for both, and a browser that gives the page no storage asks whether to go on with the
download alone. The page's WebAssembly ran against the emulator, firmware and
bootloader [EMU 2026-11-01] (`host/web/test/emu.mjs`: the known networks, the actions, export and import, reset, the
amp's idle time); against the unit in Brave on the Mac every view works [HW 2026-11-02, the views before the redesign of 87a3644,
which ran in headless Chromium against the emulated speaker's replies].

The look is a design system (below, Design system): black and white, a 2012 Apple product page made today, with
the speaker drawn on top (`<zd-speaker>`): its outline and the line down its middle, reflected on the floor as
product pictures had them; running, its LED's look
as a glow on the line, read from Diag's `led` with each refresh (`js/led.js`: the colours and animations of
`mcu/src/led.c`), sound off both ends while it plays (as far as the volume), the LED's blink while the press
dialog is open (purple; amber for an update's hold), a long job's progress round the outline. `design.html` shows the system without a speaker.

Windows: our firmware declares WinUSB for the host link's interface (Microsoft OS 2.0 descriptors, `mcu/src/msos.c`),
so it needs no driver installed; B&W's DFU bootloader declares nothing and can't be changed (its region is
protected): it wants WinUSB installed once by hand (Zadig), as do our releases before the descriptors for their
interface 3. What it can't do yet: install without a release manifest beside it (the bootloader view's Install wants a release;
files go one board at a time).

**The app** (`host/app`: `nix run .#app`, on macOS also `zd1.app`; `cargo run -p zd1-app -- [URL]`) is the page in a
window of its own, with nothing to grant: the system's web view (wry: WebKit on macOS and Linux, WebView2 on Windows),
and a script put in before the page's own (`host/app/src/polyfill.js`) that gives it `navigator.usb` with the
speaker's two devices granted from the start (03EB:2FE0, 03EB:2FF8; nothing else on the computer's USB), each WebUSB
call done in the app through nusb, and a `WebSocket` and `fetch` that reach private and link-local addresses, `.local`
names and localhost through the app (the speaker's link, with the page's `Origin`; BL2's web updater), which a web
view refuses from an HTTPS page. WebKit has no WebUSB of its own; the page and its WebAssembly are unchanged. It adds
`window.zd1app` for what no browser offers (our speakers on the network from mDNS: their AirPlay records, model
Zeppelin Air; the computer's networks, virtual ones left out), and the page asks for all of it in one place,
`js/host.js`, by what it needs (`granted`, `lan`, `speakers`, `networks`), never by name: the welcome's hints (no
chooser, plugged in connects by itself), the grant dialog left out, the speakers listed, the Lightning model's updater
looked at and looked for. Only pages from the page's origin and localhost reach the app's side; other links open in
the system's browser. macOS: View, Reload (⌘R) and zoom (⌘+, ⌘−). A page
(re)loading lets go of the devices and sockets the last one had. It loads the published page, or the URL given
(`http://localhost:8765/` for `zeppelin web`); `ZD1_APP_LOG=1` prints each request and what the page logs,
`ZD1DFU_EMU=host:port` takes the emulator's bridge for USB. The published page in the app on the Mac connected to the
unit over USB by itself and showed the running view [HW 2026-11-21, reads only]; this checkout's page did the same
over the emulator's bridge, and its WebAssembly's `Speaker.connectNet` through the app's WebSocket reached the
emulated module's link (the Noise handshake, Hello), with a `fetch` to it beside [EMU 2026-11-21: `zemu run --mcu
--keep`, `zd1-app` on a localhost page, `ws://127.0.0.1:8080/zd1`]. In the app on the Mac [HW 2026-11-21]: the
unit found by mDNS and listed, Connect over USB with nothing there saying so, Find it over this network's 256
addresses in about 25 s saying none answers. Not yet: a flash or a pairing through it.

## Goals
- **Hosted on GitHub Pages** from the public repo, with its releases: a visitor installs, updates and restores with the
  page alone. Best UX, technically excellent: one flow per job, every outcome shown, nothing to guess.
- **Our MCU firmware drives our module OS, and only that.** The stock module app has nothing our OS lacks; who wants it
  rolls both boards back. What stays is the way our OS reaches the stock escape hatches: the MCU's DFU bootloader (the
  relay) and BL2 (HCR 0x21 from the rescue, BL1's serial menu over the console).
- **Interlocks on every lever**: a speaker never lands in a pairing the tools don't understand, and every state has a
  named way out.

## Design system
Black and white; colour is the speaker's LED and nothing else. Controls come in three tiers: primary filled with
black ink (white; the source playing in the colour the LED shows for it, the one control in colour), secondary an outline with ink
of the same colour, tertiary a link; disabled fades the same drawing. Lamps (small lit LEDs) mark what is reported:
the status line, tags, notices, the banner. Words are Helvetica Neue, thin and light at size; monospace is for what the
speaker reports (versions, hashes, addresses, logs: `.data`). The one nostalgic touch is the 2012 product picture's
floor: the drawing stands on its reflection.
- **Tokens** (`www/css/tokens.css`): primitives (the greys, the LED's palette as a screen shows it, the type, space,
  radius and motion scales) and roles (surfaces, text, lines, states, controls, wells). Components use roles only.
- **Layers** (`www/style.css`): `tokens < base < layout < components < page`, so order decides, not specificity.
  `base.css` styles elements, `layout.css` the row/stack primitives, `components/` one file per component, `page.css`
  this page's parts (the bar, the hero, the job strip, the footer).
- **Components** and their markup, which the modules build (`js/ui.js` has the builders that need code: `segmented`,
  `fill` for a slider): buttons (`button` secondary, `.primary` the one action a view leads to, `.danger`, `.quiet`
  a link; `select` and the file picker drawn the same), the segmented control and the switch
  (`button.switch[aria-pressed]`), filled when chosen (the sources in `--lamp`, the LED's colour for
  each: `led.js` `lampOf`; switches white; a pick shows at once), a control waiting for the speaker (`[aria-busy]`
  from `op` until the page shows the answer; it breathes once the wait passes 200 ms, `body.waiting`), the checkbox, the lamp (`.lamp`, and the tags' and notices' own), fields, the slider, the panel (`section.panel` > `h2` +
  `.panel-body`) and the facts table, lists and receivers, tags and signal bars, notices, the banner, the choice cards (`.choices > .choice`, side by side, with numbered `.steps`), progress,
  dialogs, terminal panes, disclosures and the triage. `<zd-speaker>` (`js/zd-speaker.js`, a custom element: `mode`, `led`, `look`,
  `vol`, `press`, `progress`) is the drawing.
- **The catalogue** (`www/design.html`, linked from the footer): every token and component in each state, the speaker
  in every mode and look. A change to the system is checked there first; a new component gets a row there.

## Pairings
The MCU runs the stock app, our firmware, or sits in its DFU bootloader; the module runs the stock app or our app
partition (the boot stub, the kernel, the rescue) with the system slots. Two pairings are supported; the rest are
transit states inside a flow, each detected and each with its exit.

| | Stock module app | Our app partition and slots |
|---|---|---|
| **Stock MCU app** | **stock speaker**: the rollback target, untouched by us | transit: no knock on reg 0xC4, so the stub boots the rescue (the release's system from RAM), which answers none of the stock MCU's checks (it takes HCR 0x21 into BL2); no sound. Exit: DFU (key-hold) and the rollback or the install flow |
| **Our MCU firmware** | transit: the MCU reads the stock version string on reg 0x25 and reports state STOCK: the module is no source, the LED says attention, the page offers the two exits (install our module software; restore the MCU backup) | **the product** |
| **DFU bootloader** | the relay's target | the relay's target; the stub boots the rescue meanwhile |

BL1 talks on the UART only (its menu: `zd1 module esc`); BL2 answers on SPI (status 0x2300, HCR) and on the UART.
Our MCU firmware and our OS keep speaking what those two need, which is the stock framing and a handful of registers:
the base layer below.

**The base layer** is what every version of ours speaks for good, so that any pairing of our own versions, MCU and
OS, old and new, the rescue included, can still boot, tell what it is and update. Its meaning never changes; new
things get new registers. SPI: status 0x11 (0x2000 booting, 0x2100 ready, 0x2300 BL2), the version string 0x25, the
link protocol 0xD5, the hello 0xC3, the boot choice 0xC4, the update 0xC5 with its UART frames, shutdown 0xE2,
HCR. USB: the host link's append-only rule (`spec.lock`), the bulk pipe, the vendor's
DFU. Above the base layer the speaker's features are versioned by 0xD5's protocol number: a mismatch is a reported
state ("update pending", both versions named), never silence. So the order of the two boards' updates doesn't matter
and a slot rolled back to an older system still updates. The MCU's EEPROM block (our own, magic and CRC, beside
stock's) and the settings file (keys only ever added, `docs/module/settings.md`) already survive any version in either
direction.

## Releases
A release is built from one tag by CI (nix on Linux runners, with a binary cache: the MCU needs Microchip's x86_64
toolchain, the OS image Linux): the MCU firmware (`zd1-V.hex`), the system image (`system-V.cpio.gz`, and signed for
the network: `system-V.signed`, signed with the release key), the `.bcd` (`os-V.bcd`: stub, kernel, the
system as the rescue) and the Lightning model's `.fw` (`zd1l-V.fw`), with notes. Versions
don't order: the page compares by position in the list, never by value. The system's version is its commit; the
others' are their content, so a release whose part is the same as the speaker's leaves it alone. The MCU's: 12 hex
digits of SHA-256 over its app (`mcu/stamp.py`; the same in every release until MCU code changes, so a system-only
release over the network doesn't ask for the 5 s hold). The `.bcd`'s: `zd1.boot=` on its kernel command line, over
the stub, the kernel and the command line (`module/os/assemble.py`, payload), not the rescue, which is the release's
system and new every time: an older rescue is still the way back, and it is renewed with the stub or the kernel (over
USB: the boot image never goes over the network). That identity depends only on those: the stub is built with its
vendored crates' paths remapped (`nix/boot.nix`): their store path changes with any `Cargo.lock` change, and in
the stub's strings it reorders them, a new `zd1.boot=` from crates the stub doesn't use. A pull request's comment
says whether its boot image is the latest release's (`.github/workflows/pr.yml`). The whole image, rescue included, is `zd1.image=`: our MCU firmware
records it and has a new one's rescue install itself into a slot (`docs/module/storage.md`).

The Pages workflow (`.github/workflows/pages.yml`) attaches a tag's
images and their `manifest.json` (`zd1 image`) to the GitHub release, then builds the page, copies every
release's images (those its manifest names) beside it and writes `images/index.json`: the releases newest
first, each with its version, date, notes, and per image the file, size and SHA-256. Same origin: no GitHub API, no
rate limit, no CORS, and the page fetches an image only when it installs it. The manifest keeps older releases, which is "install a previous version" for free. Stock images for the
rollback are B&W's own update files; the page doesn't serve them (uploading them is not ours to decide: `AGENTS.md`):
it takes them as a file, or fetches them from the archive.org items `downloads/manifest.json` lists if those answer
cross-origin.

A release also carries zd1-app for computers without nix, built by the same workflow (its `app` jobs), named
`zd1-app-SYSTEM` without the version (the README links `releases/latest/download/NAME`), unsigned (macOS and Windows ask once before they open it: Control-click and Open; More info and
Run anyway): `macos.zip` (zd1.app, one binary for both CPUs, macOS 14 on: `nix/app-macos.nix`, the Intel half built
through Rosetta; its one library from the store pointed at macOS's own, checked; signed ad hoc, as Apple Silicon
wants), `windows-x64.zip` (the .exe and WebView2's loader beside it, cross-compiled with MinGW:
`nix/app-windows.nix`), and `linux-x86_64.flatpak` and `linux-aarch64.flatpak` (on GNOME's runtime, which has
WebKitGTK: `host/app/linux/io.github.pawlowskialex.zd1.yml`; Flatpak fetches the runtime from Flathub when it installs
it; the speaker's udev rule still on the host). Its icon is the speaker as the page draws it (`host/app/icon/zd1.svg`,
`nix/app-icons.nix`).

## The three views
**Not connected** is three panels: Connect (USB, or an address), Install by model (the key-hold into DFU for the
Zeppelin Air; BL2's web updater over Ethernet for the Lightning model), and Help (the requirements: Chrome, Edge,
Brave, Opera, Android Chrome too; on Windows WinUSB by hand for B&W's bootloader; Linux's udev rule shown to copy; a
stopped update, the light, the way back). A stock speaker under its own firmware never shows up on the chooser:
Install and Help say so.

**Bootloader** is the installer. From the boot log and the manifest it offers one primary action:
- **Install** on an empty or stock speaker: one flow in `host/core`, `install`, ~7 minutes with named phases on one
  progress strip. The relay of the `.bcd` (~5 min, from the bootloader: nothing of the MCU app is needed), the MCU
  firmware with its backup, start; our firmware hasn't seen this boot image, so the module's first boot is the rescue
  installing itself into a slot, which the MCU then starts once (the host only waits: `system_settled`). It lands on the network
  card: the user is at the computer and the speaker has no network yet.
- **Repair** when ours is there but didn't start: the same firmware again, the boot log shown.
- **Restore** from the backups this page kept: the tar as a download as now, and a copy in the browser's storage
  listed by date and the version it holds, so nothing has to be found again.
- **Roll back to stock**: the mirror of Install, module first: the stock `.bcd` through the relay (382 s), then the
  MCU backup (or the stock hex), start. The page then sees nothing, since the stock firmware has no host link, and
  says so beforehand.
- Advanced, folded: a file install for either image, "start the firmware".

**Running** puts what people reach for first: what it plays (source, volume, bass) with the speaker on top, then
**Network** and **Receivers** (below), **Behaviour** (the MCU's preferences: auto-switch to USB, the amp's policy and
idle time, the volume cap). Software is upkeep: up to date, it waits near the end (versions of both boards, the latest release and the verdict,
"back to slot X" and "restore the previous MCU firmware"); behind a release, a banner under the speaker says so with
the notes and one Update button that brings both boards to the release (the system, then the MCU; with a new boot
image, it and the MCU in one visit to the bootloader, its system installing itself; the Lightning model's MCU from its
system, its boot image through B&W's updater). **Diagnostics** folded, with a
"save a report" button (versions, diagnostics, both logs in one file). An **Advanced** fold: the debug services, settings export and import, reset
to defaults, the module's console (its way back from a broken image without a terminal program).

Throughout: one persistent job strip while anything runs, its phases named from the flow's events, stop where the
flow allows it; errors in the page, never `alert()`; the press dialog can be given up; a connection lost mid-job
says what state the speaker is in and what to do.

## Network and receivers
The page can only be as good as what the module tells it. Two mechanisms carry it, and nothing else is added
(`docs/module/settings.md` has their detail):
1. **One schema.** The module's state is one typed record in the protocol spec, `State` (`docs/module/settings.md`):
   its settings (the fields marked `set`, written one at a time with `SetSetting`) and its status, pushed to the
   MCU on change and read whole by the host (`ModRecord`), the same record a module API would serve as JSON. The
   Wi-Fi's state, access point and signal are status fields, `zd1-linkd` fills them in from the supplicant's control
   socket (its status once a second, its events for the failures; the supplicant runs whenever the radio is on, with
   no network configured too, so a fresh speaker can scan). Join is a result (connected, the key is wrong, not
   seen), and every status line on the page reads the same record.
2. **Other records**, made when asked (`Record`): a scan entry (SSID, signal, security), the snapservers found
   over mDNS, the known networks, AirPlay's pairings; each a message of the spec, a list a sequence of them (a u16
   length before each). The known networks become a list with a priority by order; the supplicant joins the one it
   sees. Init coalesces changes: a service restarts once after the last key of a burst settles, not once per key.
   Actions that aren't a value (a network added, forgotten or preferred, AirPlay's pairings forgotten, reset to
   defaults) are a write to a key with no state of its own: the spec's `Actions` message.

Then the network section is a flow: a status card (connected or not, which interface and network, how strong, the
address, the plain reason when it failed), the known networks with their order, forget and join-now, and "Add a
network" from the scan (signal bars, a lock, WPA3-only entries greyed with the reason) or by hand for hidden ones.
The limits are stated where they bite: the radio is 802.11b/g, 2.4 GHz only; WPA2 and WPA3 transition networks join,
WPA3-only can't (Wireless Extensions has no SAE). Receivers get a row each: switch, status from `status`, their one or
two options as settings (`airplay.pin`, `snapcast.latency`, `spotify.bitrate`), Snapcast's server from `servers` or by
hand. The snapserver itself isn't configurable from here (an HTTPS page can't reach a plain-HTTP server on the LAN):
a link to its own web UI. Each interface has the same address settings (off, DHCP, static with gateway and DNS), so
the wired port gets a fixed address too; the page shows both.

## Interlocks
One authority: the MCU knows the module's state and the flows ask it; a flow never infers a state from timing or from
what it did last. The base layer makes every refusal a reported state with its exit.

| Lever | Check | Where |
|---|---|---|
| MCU firmware alone (not in Install or Roll back) | refused when it would leave our firmware over the stock module app; a stock hex (no identification) only inside Roll back | `host/core` |
| the module got ready | the stock version string: state STOCK; a link protocol the firmware doesn't know, older or newer: state "update pending" with both versions; the base layer works in both | MCU |
| Install, Roll back | module first, both ways; each phase's precondition read before it starts (DFU present, the module's state, the slot stamps) | `host/core` |
| `Update` | refused while the module is off, in BL2, booting, or an update runs; `Dfu` refused while an update streams | MCU |
| a slot trial | only slots with a stamp are offered; a slot the updater didn't finish holds no system and the trial falls back by itself | page, MCU |
| the boot image | a relay that stops after BL2 erased the app partition leaves the module in BL2 ("Application: invalid image"): the update starts our firmware again all the same and writes the image through BL2's XModem; a page that finds our firmware with the module in BL2 offers that write ("The module's boot image is missing"). BL2 acknowledges the EOT before it is done writing (its console then says `FirmwareUpdate::processResourceData() Success`, `doFirmwareUpdate() OK`): the module is restarted once BL2's console has been quiet for 10 s, and written once more if it is in BL2 again. The page asks to stay in front meanwhile: a background tab's timers are slowed, and the relay and XModem are paced by the page [HW 2026-11-03: the hosted page's relay stopped in a background tab, BL2 left with no image; the local page's write from BL2 with a restart right after the EOT left the image invalid; with the quiet wait it booted slot B (WebUSB, 2077 blocks in 632 s)] | `host/core`, page |
| the gate | a press of ON/OFF, as now; unattended units open it for good | unchanged |
| over the network | ON/OFF held 5 s pairs the browser (`Pair`); only the spec's `net` requests travel, refused otherwise by our OS and the MCU; the system signed, no older than the running one; network settings kept once the page reaches the speaker again (`docs/protocol/net.md`) | module, MCU, page |

## Order of work
Done and seen on the unit: the stock dialect out, the module states, the State record, acknowledged V writes;
`install --no-bcd` (the whole flow three times); the schema (`State`, settings from the spec, addresses per
interface), the manifest and `zd1 image`; the Wi-Fi's status from the supplicant, the scan, the known networks taken
over, the slots' stamps; the snapservers and AirPlay's pairings as records, the receivers' options, the amp's idle
time, the page's views [2026-11-02]. Left on the unit (`units/<unit>/hw-checks.md`): the known networks' failure
cases (a wrong key, none in range, two networks). Next, in order:
1. The rest of the unit's checks; the page's Roll back on the unit (`zd1 rollback` has run as one: 2026-11-03; the
   page's Install and Update with the relay have: 2026-11-03, 2026-11-20/21).
2. Later: a small HTTP API on the module for home automation serving `State` as JSON (`docs/backlog.md`).

## Working notes for the next agent
- **The rules first** (`AGENTS.md`, and the local `CLAUDE.md` for the unit's own): a flash to the unit, a change of
  its settings and anything uploaded need the unit owner's OK each time; the amp stays short; per-unit data and the
  Wi-Fi passphrase never in a doc, a log or a commit (`zd1 state` prints the SSID: hide it when pasting).
- **Decisions already made** (`decisions.md`, the last five rows): our MCU firmware drives our OS only (the stock app
  is a reported state); a frozen base layer on the SPI link, and on the host link HELLO + `Dfu` across versions; one
  typed schema (`State`) for settings and status, settings its writable fields, keys = field names with dots; the same
  address settings per interface; there are **no units in the wild**, so backwards compatibility is never a reason
  (the host link breaks when a change wants it, protocol 3 now: bump `VERSION`, run `protocol/gen` with
  `--break`). "Pretty" means technically elegant: few mechanisms, each doing one job.
- **The unit**: what is installed on it is in `units/<unit>/status.md`. The known Wi-Fi networks are in
  `/data/zd1/networks`; `zd1 wifi --known` lists them.
- **The loop**: `nix develop` for every host tool (`zd1`, `zemu`, `cargo`: outside it `zd1` isn't on the PATH and
  `zemu --host` fails with exit 127). Nix builds the files git tracks: `git add` new files. Commit before a flash so
  the stamps name a commit. After a spec edit, both specs, run `protocol/gen` (`cd protocol/gen && cargo run`): it
  writes the MCU's two headers, the two C tests, `docs/protocol/{host,registers}.md` and `spec.lock`. The module's
  crates (`zd1-linkd`, `zd1-init`) don't compile on macOS (Linux ioctls): `nix build .#os-image`, on
  the Linux builder, is their check; `cargo test -p zd1-settings -p zd1-hostlink -p zd1-link -p zd1-host` runs here.
- **The emulator**: `zemu run --mcu -q --host 'zd1 state' ...` boots our OS with our MCU firmware and runs host
  commands (the gate open). Its dev boot has no slots: a slot trial (`zd1 update`'s last step, `install`) gets no
  verdict there; slot work needs `--nand --allow-panic` (`docs/module/updater.md`, Working notes), e.g. the repair
  rehearsal: `zemu run --nand --mcu --allow-panic --timeout 1500 --until 'slot a: .* installed' --until '\[os\] up'
  --host 'zd1 bootloader' --host 'zd1 install --no-bcd --yes --unit $RUN'` (the run's first boot installs slot A from
  the rescue; `--no-bcd` is the repair path, the boot image's own install: `docs/module/storage.md`). `zemu run stock --mcu` is the stock module app under our MCU
  (state STOCK). The emulated module is never starved, so the link's resend never fires there.
- **The link's lesson of 2026-10-31** (`docs/protocol/sequences.md`, Our OS, point 6): a V write to a busy module
  can arrive short and used to wedge the slave's parser for good; now the MCU waits for the write's echo and sends
  again, and `zd1-linkd` drops a half-received request after 100 ms. If reads ever answer nothing again, restart
  `zd1-linkd` on the module (`zd1 console run 'zd1-ctl restart zd1-linkd'`) and look for what wrote during its
  start.
- **Where the pieces are**: the schema `protocol/host/src/lib.rs` (`State`, `ScanEntry`, `KnownNetwork`,
  `Snapserver`, `Pairing`, `Actions`, `settings()`, `actions()`, `Field.key()`), its macros `macros.rs` (`set FORMAT = "DEFAULT"`, `[module]`), the codec's lists
  (`codec::decode_list`); the module's side `module/os/apps/zd1-settings` (validation from the spec,
  `record_values`, `wpa_conf`, the networks file and its old lines, `act_in`), `zd1-net/src/wpa.rs` (the supplicant's control socket: `Watch` for the status,
  `scan_results`, the `wpa_state` and event mapping with tests), `zd1-linkd` (`state_record`, `scan_record`, `networks_record`, `servers_record` (mDNS in a thread), `pairings_record`, `read_stamps`,
  `push_state`, records by number on the configuration channel), `zd1-init/src/system.rs` (`wifi`, `address()` for
  both interfaces), `zd1-init/src/supervisor.rs` (`SETTLE`, `restart_at`); the MCU `mcu/src/dm870.c` (`dm870_record`,
  the State cache, `write_v_once`'s echo), `hostif.c`; the host `host/core/src/settings.rs` (`state`, `record`,
  `list_of`, `scan`, `networks`, `join` (`wifi.add`), `export` / `import`, `shown`), `speaker.rs` (the sentences, the play choices), `backup.rs`, `install.rs`, `plan.rs` and `upgrade.rs` (a speaker brought to a release), `bl2web.rs`; the
  page `host/web/src/lib.rs` (`state()`, `list(record)`, `exportSettings`, `Bootloader.install` / `rollback`,
  `Speaker.plan` / `upgrade` (host/core's `upgrade`, with the page's `PageHost`: WebUSB, its network session, its fetch to BL2, the release's files, events.backup), `connectNet`, `spec()`), `www/app.js` (the wiring) and its ES modules in `www/js/` (no build step): `connection.js` (`events`,
  `connect`, `job`), `backups.js` (IndexedDB), `network.js` (`drawSettings`, `wifiStatus`), `receivers.js`,
  `software.js` (`drawDfu`, `drawInstall`, `drawReleases`, `drawUpdate`, `runPlan`: the plan and its run are host/core's), `console.js`
  (the console pane), `zd1l.js` + `bl2.js` (BL2's web updater: host/core's `bl2web` through the page's fetch, read in zd1-app, blind in a browser; the ZD1L's install by address), `speaker.js`, `hero.js` (the top: the drawing, the
  title, the status), `led.js`, `zd-speaker.js`, `diagnostics.js`, `ui.js`, `shared.js`, `design.js` (the catalogue);
  the local manifest
  `tools/zeppelin/web.py`; the workflow `.github/workflows/pages.yml`.
- **The supplicant's events, unverified**: the mapping of `CTRL-EVENT-SSID-TEMP-DISABLED reason=WRONG_KEY`,
  `CTRL-EVENT-NETWORK-NOT-FOUND` and the handshake-failed line is from wpa_supplicant 2.11's sources, not yet seen
  on the unit (the emulator has no radio): the wrong-key and unknown-network checks on the unit are the test.
  `zd1-net` builds on macOS (its Linux ioctls are `cfg`'d out) so `cargo test -p zd1-net` runs the parsers here.
- **The page without a device**: a stand-in for `pkg/zd1_web.js` (the real `spec()` and `imageInfo()`, a canned
  `Speaker` and `Bootloader`) served beside the built page draws every view in a headless Chromium (`--screenshot`,
  `--dump-dom`): how the views were checked. It isn't in the repo (it was a scratch tool); the emulator test is.
- **The State record after a write**: `zd1-linkd` pushes it right after a host's write, queued before the write's
  read-back, so a read after `SetSetting` sees the change (the once-a-second push alone left it a second stale).
- **Memory for an agent with the project's memory directory**: `module-state-schema`, `no-stock-app-compat`,
  `no-backwards-compat`, `amp-power-fragile`, `hardware-over-emulator`, `docs-current-state`.
