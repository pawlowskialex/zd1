//! The update plan (docs/web.md, Updates): the cheapest sequence of routes that brings a speaker to a release, from
//! what the speaker and the release say. Pure: [`crate::upgrade`] reads the [`Facts`] from the speaker, runs the first
//! [`Step`] with the flows there are (`update`, `install`, `flash`, `bl2web`), reads them again and plans again, for
//! `zd1 upgrade` and the page alike.
//!
//! A route changes the speaker's [`State`]: which parts are behind (the module's boot image, its system, the main
//! board's firmware), what the main board can do, whether an MCU app is staged on the module. Its cost is its time
//! plus what it asks of a person (a hold of ON/OFF, unplugging the speaker); the plan is the shortest path to the
//! state with the fewest parts behind. The routes are one table ([`ROUTES`]: name, time, holds, what a person reads),
//! their preconditions and effects [`applies`] and [`apply`], as the docs have them (docs/module/updater.md, The
//! flows); a part a route brings as the boot image's rescue is not copied again when a slot already holds those bytes
//! (module/os/apps/zd1-init, self_install).

use std::collections::{BinaryHeap, HashMap};

/// Which kind of speaker, for the routes: what its main board's bootloader takes (the host link's `Model` says which
/// speaker; a firmware older than that field: told by its refusal of `Dfu`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Model {
    /// B&W's DFU bootloader (our preloader behind it), the relay: the Zeppelin Air
    Dfu,
    /// B&W's "Net HBL", no USB DFU: the main board's firmware from the module, both chips from a `.fw` of the model's
    /// own through BL2's web updater: the Zeppelin Air with Lightning, the A7
    Hbl,
}

/// How the front-end reaches the speaker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Link {
    Usb,
    Net,
}

/// What the module runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Module {
    /// our OS from a system slot
    Os,
    /// our OS as the boot image's rescue: no system in a slot
    Rescue,
    /// BL2, with no boot image to start (a boot image's write that stopped)
    Bl2,
    /// B&W's software (an install that stopped after the main board)
    Stock,
}

/// What the release offers (images/index.json).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Has {
    /// the module's system (USB)
    pub system: bool,
    /// ... signed for the network
    pub signed: bool,
    /// the Zeppelin Air's boot image (`os-V.bcd`)
    pub bcd: bool,
    /// the main board's firmware (`zd1-V.hex`, DFU)
    pub mcu: bool,
    /// this model's `.fw` (both chips, BL2's web updater: a Lightning model's, an A7's)
    pub fw: bool,
}

/// What a plan starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Facts {
    pub model: Model,
    pub link: Link,
    pub module: Module,
    /// behind the release: the module's boot image, its system, the main board's firmware
    pub boot: bool,
    pub system: bool,
    pub mcu: bool,
    /// the rescue that runs (`Module::Rescue`) is the release's system
    pub rescue_is_release: bool,
    /// the module on wired Ethernet with an address the front-end knows (BL2's web updater has no Wi-Fi)
    pub ethernet: bool,
    /// the main board's firmware has `Allow` (it takes an app from the module after a hold), and starts BL2's web
    /// updater on this model (`updater`: `Bl2Web`; a Lightning model's `Bl2Updater` before it)
    pub allow: bool,
    pub updater: bool,
    /// an MCU app is staged on the module: a system from before 0.5.1 keeps it, a later one until the main board runs
    /// it. A rescue from before 0.5.1 serves it to B&W's bootloader instead of starting BL2 (docs/mcu/bootloader-hbl.md);
    /// which rescue a boot image holds the speaker doesn't say, so any boot image this plan didn't write counts as such
    pub staged: bool,
    pub has: Has,
}

/// A way to bring parts of the speaker to the release.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Route {
    /// the system over USB into the slot that doesn't run, started once (`update::system`)
    SystemUsb,
    /// the system over USB, a hold (`Hold` APP), then its slot started once: at its ready the main board takes the app
    /// the system carries from the module (B&W's bootloader on a ZD1L, our preloader on a ZD1)
    SystemFollow,
    /// a hold (`Hold` APP), then a module restart: the main board takes the app the running system carries
    Follow,
    /// the signed system over the network, allowed by a hold, which also allows the main board the app it carries
    SystemNet,
    /// the rescue into a slot (`install::system_from_rescue`)
    Rescue,
    /// the main board's firmware over DFU, a backup first (`flash`)
    Dfu,
    /// the boot image through the DFU bootloader's relay; its rescue then installs itself (`install::boot_image`,
    /// which writes it through BL2's XModem when the relay stops with the module in BL2)
    Relay,
    /// the boot image and the main board's firmware in one visit to the bootloader, the system from the rescue
    /// (`install::install`)
    Install,
    /// a model with B&W's "Net HBL": a hold (`Hold` BL2WEB), the main board into that bootloader, the module into BL2's
    /// web updater on its Ethernet, the release's `.fw` for the model to it: both chips, the system from the rescue
    Updater,
    /// a Zeppelin Air over the network: a hold (`Hold` BL2WEB), the module into BL2's web updater on its Ethernet, the release's
    /// `.bcd` to it: the boot image, the system from the rescue (the 2010 BL2 takes no MCU part). Over USB the relay
    /// brings the same with no hold and every step read
    Bl2Web,
    /// that updater by hand: the speaker unplugged, ON/OFF held while plugging it in, the `.fw` by address
    KeyHold,
}

/// A route in one row: what the plan counts and what a person reads.
pub struct Def {
    pub route: Route,
    pub name: &'static str,
    /// its time, s (docs/module/updater.md: measured where it ran on a unit, else the emulator's or a guess)
    pub secs: u32,
    /// the holds of ON/OFF it asks for
    pub holds: u32,
    /// a person does all of it, the speaker unplugged: the front-end only says how
    pub by_hand: bool,
    /// what the job is called while it runs
    pub phase: &'static str,
    /// what it does, read out before it starts (`{mcu}`: [`Step::says`] fills it)
    pub says: &'static str,
}

/// The routes, in [`Route`]'s order.
pub static ROUTES: [Def; 11] = [
    Def {
        route: Route::SystemUsb,
        name: "system-usb",
        secs: 120,
        holds: 0,
        by_hand: false,
        phase: "the module's system",
        says: "the module's system goes into the slot that doesn't run (the old one stays as the way back) and starts \
               once",
    },
    Def {
        route: Route::SystemFollow,
        name: "system-follow",
        secs: 200,
        holds: 1,
        by_hand: false,
        phase: "the module's system, the main board's firmware from it",
        says: "the module's system goes into the slot that doesn't run (the old one stays as the way back); someone at \
               the speaker allows the main board the firmware it carries (ON/OFF held 5 s while its light flashes \
               amber); the slot starts once, and the main board leaves USB for about a minute, its light blinking \
               white, and comes back with it",
    },
    Def {
        route: Route::Follow,
        name: "follow",
        secs: 100,
        holds: 1,
        by_hand: false,
        phase: "the main board's firmware, from the module",
        says: "someone at the speaker allows the main board the firmware the module's system carries (ON/OFF held 5 s \
               while its light flashes amber); the module restarts, and the main board leaves USB for about a minute \
               and comes back with it",
    },
    Def {
        route: Route::SystemNet,
        name: "system-net",
        secs: 70,
        holds: 1,
        by_hand: false,
        phase: "the module's system",
        says: "someone at the speaker allows it (ON/OFF held 5 s while its light flashes amber); the module's system \
               goes into the slot that doesn't run (the old one stays as the way back) and the speaker restarts on \
               it{mcu}; the connection comes back by itself",
    },
    Def {
        route: Route::Rescue,
        name: "rescue",
        secs: 70,
        holds: 0,
        by_hand: false,
        phase: "the module's system",
        says: "the release's system goes from the boot image into the slot that doesn't run, and starts once",
    },
    Def {
        route: Route::Dfu,
        name: "dfu",
        secs: 40,
        holds: 0,
        by_hand: false,
        phase: "the main board's firmware",
        says: "the main board's firmware goes on over its bootloader (a backup of it first)",
    },
    Def {
        route: Route::Relay,
        name: "relay",
        secs: 430,
        holds: 0,
        by_hand: false,
        phase: "the module's boot image",
        says: "the module's boot image (its start-up, and the release's system as its rescue) is rewritten through the \
               bootloader; the release's system then goes from it into the slot that doesn't run",
    },
    Def {
        route: Route::Install,
        name: "install",
        secs: 450,
        holds: 0,
        by_hand: false,
        phase: "the module's boot image and the main board's firmware",
        says: "the module's boot image (its start-up, and the release's system as its rescue) and the main board's \
               firmware (a backup of it first) go on from the bootloader; the release's system then goes from the boot \
               image into the slot that doesn't run",
    },
    Def {
        route: Route::Updater,
        name: "updater",
        secs: 600,
        holds: 1,
        by_hand: false,
        phase: "the speaker's updater",
        says: "someone at the speaker starts its updater (ON/OFF held 5 s while its light flashes amber, then let go); \
               the speaker leaves, its module runs B&W's updater on the Ethernet cable, which takes the release's file \
               for both chips, and it restarts with our software, the release's system going into the slot that \
               doesn't run: its power and cable in meanwhile. Nothing written, a power cut takes it back to what it had",
    },
    Def {
        route: Route::Bl2Web,
        name: "bl2-web",
        secs: 300,
        holds: 1,
        by_hand: false,
        phase: "the module's boot image, through its updater",
        says: "someone at the speaker starts its module's updater (ON/OFF held 5 s while its light flashes amber); the \
               module leaves the network and runs B&W's updater on the Ethernet cable, which takes the release's boot \
               image (and with it the release's system), then starts again with our software: its cable in meanwhile. \
               With nothing written it comes back by itself after 20 minutes",
    },
    Def {
        route: Route::KeyHold,
        name: "key-hold",
        secs: 600,
        holds: 1,
        by_hand: true,
        phase: "the speaker's updater, by hand",
        says: "the speaker unplugged from the mains, ON/OFF held while plugging it in (its light goes white), an \
               Ethernet cable to the router, then the release's file to its updater by its address",
    },
];

impl Route {
    /// Its row of [`ROUTES`].
    pub fn def(self) -> &'static Def {
        &ROUTES[self as usize]
    }

    pub fn name(self) -> &'static str {
        self.def().name
    }

    /// What it costs: its time, a hold as 30 s, a route by hand as 15 minutes more (a person walking to the speaker
    /// and back, its plug in their hand).
    pub fn cost(self) -> u32 {
        let d = self.def();
        d.secs + 30 * d.holds + if d.by_hand { 900 } else { 0 }
    }
}

/// The speaker as a plan sees it: [`Facts`]' parts and abilities, changed by each route.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct State {
    pub boot: bool,
    pub system: bool,
    pub mcu: bool,
    pub module: Module,
    pub allow: bool,
    pub updater: bool,
    pub staged: bool,
    /// the boot image's rescue is from before 0.5.1 (any this plan didn't write)
    pub old_rescue: bool,
    pub rescue_is_release: bool,
}

impl State {
    pub fn from(f: &Facts) -> State {
        State {
            boot: f.boot,
            system: f.system,
            mcu: f.mcu,
            module: f.module,
            allow: f.allow,
            updater: f.updater,
            staged: f.staged,
            old_rescue: true,
            rescue_is_release: f.rescue_is_release,
        }
    }

    /// Parts behind.
    pub fn left(&self) -> u32 {
        self.boot as u32 + self.system as u32 + self.mcu as u32
    }

    fn ours(&self) -> bool {
        matches!(self.module, Module::Os | Module::Rescue)
    }

    /// The release on the main board: it has every request, and runs what the release's system carries.
    fn mcu_now(&mut self) {
        self.mcu = false;
        self.allow = true;
        self.updater = true;
    }

    /// The release's system in a slot: it stages the app it carries while the main board runs another.
    fn system_now(&mut self) {
        self.system = false;
        self.module = Module::Os;
        self.staged = self.mcu;
    }

    /// The release's boot image: its rescue is the release's system, and follows the asks (0.5.1 on).
    fn boot_now(&mut self) {
        self.boot = false;
        self.old_rescue = false;
        self.system_now();
    }
}

/// Whether `r` can run on `s` (with `f`'s fixed facts), and if it does anything.
pub fn applies(r: Route, f: &Facts, s: &State) -> bool {
    let usb = f.link == Link::Usb;
    let dfu = f.model == Model::Dfu;
    let os = s.module == Module::Os;
    match r {
        Route::SystemUsb => usb && s.ours() && f.has.system && s.system,
        Route::SystemFollow => usb && s.ours() && f.has.system && s.system && s.mcu && s.allow,
        Route::Follow => usb && os && !s.system && s.mcu && s.allow,
        Route::SystemNet => !usb && os && f.has.signed && s.system,
        Route::Rescue => usb && s.module == Module::Rescue && s.rescue_is_release && s.system,
        Route::Dfu => dfu && usb && f.has.mcu && s.mcu,
        Route::Relay => dfu && usb && f.has.bcd && s.boot && s.module != Module::Stock,
        Route::Install => dfu && usb && f.has.bcd && f.has.mcu && (s.boot || s.module == Module::Stock),
        Route::Updater => {
            !dfu && f.has.fw
                && f.ethernet
                && s.ours()
                && s.updater
                && !(s.staged && s.old_rescue)
                && (s.boot || s.system || s.mcu)
        }
        Route::Bl2Web => dfu && !usb && f.has.bcd && f.ethernet && s.ours() && s.updater && s.boot,
        Route::KeyHold => !dfu && f.has.fw && (s.boot || s.system || s.mcu || !os),
    }
}

/// `s` after `r` (which [`applies`]).
pub fn apply(r: Route, s: &State) -> State {
    let mut n = *s;
    match r {
        Route::SystemUsb => n.system_now(),
        Route::SystemFollow => {
            n.mcu_now();
            n.system_now();
        }
        Route::Follow => {
            n.mcu_now();
            n.staged = false;
        }
        Route::SystemNet => {
            // the update's hold also allows the main board the app the system carries
            if n.mcu && n.allow {
                n.mcu_now();
            }
            n.system_now();
        }
        Route::Rescue => {
            n.system_now();
            n.rescue_is_release = false;
        }
        Route::Dfu => {
            n.mcu_now();
            n.staged = n.staged && n.system;
        }
        Route::Relay | Route::Bl2Web => n.boot_now(),
        Route::Install | Route::Updater | Route::KeyHold => {
            n.mcu_now();
            n.boot_now();
        }
    }
    n
}

/// One route of a plan, and the parts it brings to the release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub route: Route,
    pub boot: bool,
    pub system: bool,
    pub mcu: bool,
}

impl Step {
    /// What it does, for a person: the route's sentence, with its time when that is minutes.
    pub fn says(&self) -> String {
        let d = self.route.def();
        let mcu = if self.mcu { ", the main board taking its firmware from it" } else { "" };
        let mins = (d.secs + 30) / 60;
        let time = if mins >= 4 { format!(" (about {mins} minutes)") } else { String::new() };
        format!("{}{time}", d.says.replace("{mcu}", mcu))
    }
}

/// How the parts a plan leaves could still get there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// nothing is left
    Done,
    /// over USB: the link this plan has doesn't carry it
    Usb,
    /// by hand ([`Route::KeyHold`])
    ByHand,
    /// not with this release's files, from this state
    Nothing,
}

/// What a plan leaves behind, and how it could still get there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Left {
    pub boot: bool,
    pub system: bool,
    pub mcu: bool,
    pub how: How,
}

impl Left {
    pub fn any(&self) -> bool {
        self.boot || self.system || self.mcu
    }

    /// The parts left, as a sentence starts with them ("" when nothing is left): "The boot image and the system".
    pub fn what(&self) -> String {
        let parts: Vec<&str> =
            [(self.boot, "the boot image"), (self.system, "the system"), (self.mcu, "the main board's firmware")]
                .iter()
                .filter_map(|&(left, what)| left.then_some(what))
                .collect();
        let what = match parts.as_slice() {
            [] => return String::new(),
            [one] => one.to_string(),
            [first @ .., last] => format!("{} and {last}", first.join(", ")),
        };
        format!("{}{}", what[..1].to_uppercase(), &what[1..])
    }

    /// In a sentence ("" when nothing is left): "The boot image and the system: over USB (...)."
    pub fn says(&self) -> String {
        if !self.any() {
            return String::new();
        }
        let how = match self.how {
            How::ByHand => format!("by hand ({})", Route::KeyHold.def().says),
            How::Usb => "over USB (connect it with a cable, then update again)".into(),
            How::Done | How::Nothing => "not from here with this release's files".into(),
        };
        format!("{}: {how}.", self.what())
    }
}

/// The cheapest plan: its steps, what it costs, and the parts no route brings from here (`left_*`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub steps: Vec<Step>,
    pub secs: u32,
    pub cost: u32,
    pub left_boot: bool,
    pub left_system: bool,
    pub left_mcu: bool,
}

/// The plan for `f`: of the states the routes reach, one with the fewest parts behind, by the cheapest path. Routes a
/// person does all of (`Route::by_hand`) only with `by_hand`: the front-end runs the plan without them, and says what
/// the plan with them would do about the parts left.
pub fn plan(f: &Facts, by_hand: bool) -> Plan {
    let start = State::from(f);
    let mut best: HashMap<State, (u32, Option<(State, Route)>)> = HashMap::new();
    let mut heap = BinaryHeap::new();
    best.insert(start, (0, None));
    heap.push(std::cmp::Reverse((0u32, start)));
    while let Some(std::cmp::Reverse((c, s))) = heap.pop() {
        if best.get(&s).is_some_and(|&(b, _)| b < c) {
            continue;
        }
        for r in ROUTES.iter().map(|d| d.route) {
            if !applies(r, f, &s) || (r.def().by_hand && !by_hand) {
                continue;
            }
            let n = apply(r, &s);
            let nc = c + r.cost();
            if best.get(&n).is_none_or(|&(b, _)| nc < b) {
                best.insert(n, (nc, Some((s, r))));
                heap.push(std::cmp::Reverse((nc, n)));
            }
        }
    }
    // the goal: fewest parts behind, then cheapest, then the fewest steps (a tie between equal routes stays stable)
    let steps_to = |s: &State| {
        let mut n = 0;
        let mut at = *s;
        while let Some((p, _)) = best[&at].1 {
            n += 1;
            at = p;
        }
        n
    };
    let goal = *best
        .iter()
        .min_by_key(|(s, (c, _))| (s.left(), *c, steps_to(s), **s))
        .map(|(s, _)| s)
        .expect("the start is in it");
    let mut steps = Vec::new();
    let mut at = goal;
    while let Some((p, r)) = best[&at].1 {
        steps.push(Step { route: r, boot: p.boot && !at.boot, system: p.system && !at.system, mcu: p.mcu && !at.mcu });
        at = p;
    }
    steps.reverse();
    Plan {
        secs: steps.iter().map(|s| s.route.def().secs).sum(),
        cost: best[&goal].0,
        steps,
        left_boot: goal.boot,
        left_system: goal.system,
        left_mcu: goal.mcu,
    }
}

/// What `p` (the plan for `f` without routes by hand) leaves, and how that could still get there: by hand when the
/// plan with those routes brings more, over USB when the link is the network.
pub fn left(f: &Facts, p: &Plan) -> Left {
    let n = |p: &Plan| p.left_boot as u32 + p.left_system as u32 + p.left_mcu as u32;
    let how = if n(p) == 0 {
        How::Done
    } else if n(&plan(f, true)) < n(p) {
        How::ByHand
    } else if f.link == Link::Net {
        How::Usb
    } else {
        How::Nothing
    };
    Left { boot: p.left_boot, system: p.left_system, mcu: p.left_mcu, how }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_HAS: Has = Has { system: true, signed: true, bcd: true, mcu: true, fw: true };

    fn facts(model: Model, link: Link) -> Facts {
        Facts {
            model,
            link,
            module: Module::Os,
            boot: true,
            system: true,
            mcu: true,
            rescue_is_release: false,
            ethernet: true,
            allow: true,
            updater: true,
            staged: false,
            has: ALL_HAS,
        }
    }

    fn plan_auto(f: &Facts) -> Plan {
        plan(f, false)
    }

    fn routes(p: &Plan) -> Vec<Route> {
        p.steps.iter().map(|s| s.route).collect()
    }

    /// Every combination of the facts (the release's images all there, or each one missing).
    fn every() -> Vec<Facts> {
        let mut out = Vec::new();
        for model in [Model::Dfu, Model::Hbl] {
            for link in [Link::Usb, Link::Net] {
                for module in [Module::Os, Module::Rescue, Module::Bl2, Module::Stock] {
                    for bits in 0u32..256 {
                        let bit = |k: u32| bits >> k & 1 == 1;
                        for missing in 0..6 {
                            let mut has = ALL_HAS;
                            match missing {
                                1 => has.system = false,
                                2 => has.signed = false,
                                3 => has.bcd = false,
                                4 => has.mcu = false,
                                5 => has.fw = false,
                                _ => {}
                            }
                            out.push(Facts {
                                model,
                                link,
                                module,
                                boot: bit(0),
                                system: bit(1),
                                mcu: bit(2),
                                rescue_is_release: bit(3),
                                ethernet: bit(4),
                                allow: bit(5),
                                updater: bit(6),
                                staged: bit(7),
                                has,
                            });
                        }
                    }
                }
            }
        }
        out
    }

    /// The best (parts left, cost) of every sequence of up to `depth` routes, by brute force.
    fn brute(f: &Facts, by_hand: bool, s: State, depth: u32, cost: u32, best: &mut (u32, u32)) {
        let here = (s.left(), cost);
        if here < *best {
            *best = here;
        }
        if depth == 0 {
            return;
        }
        for r in ROUTES.iter().map(|d| d.route) {
            if applies(r, f, &s) && (by_hand || !r.def().by_hand) {
                brute(f, by_hand, apply(r, &s), depth - 1, cost + r.cost(), best);
            }
        }
    }

    #[test]
    fn as_good_as_every_sequence() {
        for f in every() {
            for by_hand in [false, true] {
                let p = plan(&f, by_hand);
                let mut best = (u32::MAX, u32::MAX);
                brute(&f, by_hand, State::from(&f), 4, 0, &mut best);
                let left = p.left_boot as u32 + p.left_system as u32 + p.left_mcu as u32;
                assert_eq!((left, p.cost), best, "{f:?} by hand {by_hand}: {:?}", routes(&p));
            }
        }
    }

    #[test]
    fn every_step_brings_something_and_runs() {
        for (f, by_hand) in every().into_iter().flat_map(|f| [(f, false), (f, true)]) {
            let p = plan(&f, by_hand);
            assert!(by_hand || p.steps.iter().all(|s| !s.route.def().by_hand), "{f:?}: {:?}", routes(&p));
            let mut s = State::from(&f);
            for st in &p.steps {
                assert!(applies(st.route, &f, &s), "{f:?}: {:?} doesn't run here", st.route);
                let n = apply(st.route, &s);
                assert!(n.left() < s.left() || n.module != s.module || n.staged != s.staged, "{f:?}: {:?}", st.route);
                s = n;
            }
            assert!(p.steps.len() <= 3, "{f:?}: {:?}", routes(&p));
        }
    }

    #[test]
    fn the_table_is_the_routes() {
        for (k, d) in ROUTES.iter().enumerate() {
            assert_eq!(d.route as usize, k, "{} is out of its place", d.name);
            assert!(std::ptr::eq(d.route.def(), d));
            assert_eq!(ROUTES.iter().filter(|o| o.name == d.name).count(), 1, "{} twice", d.name);
            assert_eq!(d.says.contains("{mcu}"), d.route == Route::SystemNet);
        }
    }

    #[test]
    fn no_route_twice_and_bl2_web_only_over_the_network() {
        // what the runner counts on: a plan never has a route twice (one that ran and is planned again didn't bring
        // what it says)
        for (f, by_hand) in every().into_iter().flat_map(|f| [(f, false), (f, true)]) {
            let r = routes(&plan(&f, by_hand));
            for (k, x) in r.iter().enumerate() {
                assert!(!r[..k].contains(x), "{f:?}: {r:?}");
            }
            assert!(f.link == Link::Net || !r.contains(&Route::Bl2Web), "{f:?}: {r:?}");
        }
    }

    #[test]
    fn what_is_left_and_how() {
        // a ZD1 over the network without Ethernet: the boot image over USB
        let f = Facts { ethernet: false, ..facts(Model::Dfu, Link::Net) };
        let l = left(&f, &plan_auto(&f));
        assert_eq!((l.boot, l.system, l.mcu, l.how), (true, false, false, How::Usb));
        assert!(l.says().starts_with("The boot image: over USB"), "{}", l.says());
        // a ZD1L without Ethernet: by hand
        let f = Facts { ethernet: false, ..facts(Model::Hbl, Link::Usb) };
        assert_eq!(left(&f, &plan_auto(&f)).how, How::ByHand);
        // a release without the Lightning model's file: nothing brings its boot image
        let f = Facts { has: Has { fw: false, ..ALL_HAS }, ..facts(Model::Hbl, Link::Usb) };
        assert_eq!(left(&f, &plan_auto(&f)).how, How::Nothing);
        // all of it brought
        let f = facts(Model::Dfu, Link::Usb);
        let l = left(&f, &plan_auto(&f));
        assert_eq!((l.any(), l.how, l.says()), (false, How::Done, String::new()));
    }

    #[test]
    fn a_step_in_words() {
        let p = plan_auto(&facts(Model::Dfu, Link::Net));
        assert!(p.steps[0].says().contains("the main board taking its firmware from it"));
        assert!(p.steps[1].says().ends_with("(about 5 minutes)"), "{}", p.steps[1].says());
        let f = Facts { mcu: false, boot: false, ..facts(Model::Dfu, Link::Net) };
        assert!(!plan_auto(&f).steps[0].says().contains("main board"));
    }

    #[test]
    fn a_part_once_where_it_can() {
        // the main board written twice only where nothing else gets there: a ZD1L whose main board can't start its
        // updater yet (or a staged app an old rescue would serve) and a boot image behind
        for f in every() {
            let p = plan(&f, false);
            let writes_mcu = |r: Route| {
                matches!(
                    r,
                    Route::SystemFollow | Route::Follow | Route::Dfu | Route::Install | Route::Updater | Route::KeyHold
                )
            };
            let n = p.steps.iter().filter(|s| writes_mcu(s.route)).count();
            if n > 1 {
                assert_eq!(f.model, Model::Hbl, "{f:?}: {:?}", routes(&p));
                assert!(!f.updater || f.staged, "{f:?}: {:?}", routes(&p));
            }
        }
    }

    #[test]
    fn the_cases_people_have() {
        // the owner's ZD1 over the network, everything behind: the system and the main board in one hold, the boot
        // image through BL2's web updater (its rescue finds the system in a slot already)
        let p = plan_auto(&facts(Model::Dfu, Link::Net));
        assert_eq!(routes(&p), [Route::SystemNet, Route::Bl2Web]);
        assert!(!p.left_boot && !p.left_system && !p.left_mcu);
        // ... a main board too old for Bl2Web: the update brings one that has it
        let f = Facts { updater: false, ..facts(Model::Dfu, Link::Net) };
        assert_eq!(routes(&plan_auto(&f)), [Route::SystemNet, Route::Bl2Web]);
        // ... no Ethernet: the boot image needs USB
        let f = Facts { ethernet: false, ..facts(Model::Dfu, Link::Net) };
        let p = plan_auto(&f);
        assert_eq!(routes(&p), [Route::SystemNet]);
        assert!(p.left_boot);
        // ... over USB, Ethernet or not: one visit to the bootloader (the relay needs no hold, and every step is read)
        assert_eq!(routes(&plan_auto(&facts(Model::Dfu, Link::Usb))), [Route::Install]);
        let f = Facts { ethernet: false, ..facts(Model::Dfu, Link::Usb) };
        assert_eq!(routes(&plan_auto(&f)), [Route::Install]);
        // ... its module in BL2 with no boot image to start (a write that stopped): the relay again, with the main
        // board's firmware if that is behind
        let f = Facts { module: Module::Bl2, mcu: false, ..facts(Model::Dfu, Link::Usb) };
        assert_eq!(routes(&plan_auto(&f)), [Route::Relay]);
        let f = Facts { module: Module::Bl2, ..facts(Model::Dfu, Link::Usb) };
        assert_eq!(routes(&plan_auto(&f)), [Route::Install]);
        // ... the boot image current: the system over USB, the main board over DFU (a backup first)
        let f = Facts { boot: false, ..facts(Model::Dfu, Link::Usb) };
        assert_eq!(routes(&plan_auto(&f)), [Route::Dfu, Route::SystemUsb]);
        // a ZD1L on 0.5.1 or later, everything behind, Ethernet: its updater alone
        assert_eq!(routes(&plan_auto(&facts(Model::Hbl, Link::Usb))), [Route::Updater]);
        assert_eq!(routes(&plan_auto(&facts(Model::Hbl, Link::Net))), [Route::Updater]);
        // jurajs5's: 0.5.0's system kept its app staged (an old rescue would serve it): the system and the main board
        // from the module first, then the updater
        let f = Facts { staged: true, ..facts(Model::Hbl, Link::Usb) };
        assert_eq!(routes(&plan_auto(&f)), [Route::SystemFollow, Route::Updater]);
        // a main board too old to start the updater: the same
        let f = Facts { updater: false, ..facts(Model::Hbl, Link::Usb) };
        assert_eq!(routes(&plan_auto(&f)), [Route::SystemFollow, Route::Updater]);
        // no Ethernet: the system and the main board from the module; the boot image is left, by hand the key-hold
        // does it all
        let f = Facts { ethernet: false, ..facts(Model::Hbl, Link::Usb) };
        let p = plan_auto(&f);
        assert_eq!(routes(&p), [Route::SystemFollow]);
        assert!(p.left_boot);
        assert_eq!(routes(&plan(&f, true)), [Route::KeyHold]);
        // the boot image current, a ZD1L: the system and the main board from the module, no updater
        let f = Facts { boot: false, ..facts(Model::Hbl, Link::Usb) };
        assert_eq!(routes(&plan_auto(&f)), [Route::SystemFollow]);
        // up to date: nothing
        let f = Facts { boot: false, system: false, mcu: false, ..facts(Model::Dfu, Link::Usb) };
        assert!(plan_auto(&f).steps.is_empty());
    }
}
