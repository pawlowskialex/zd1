// The software: the bootloader's view (install, repair, roll back), the slots, the releases, installs from files.
import { imageInfo } from "../pkg/zd1_web.js";
import { backups, drawBackups, restoreBackup } from "./backups.js";
import { act, connect, connectNet, identity, job, show } from "./connection.js";
import { app } from "./shared.js";
import { modelOf, refresh } from "./speaker.js";
import { $, ask, el, failed, names, notice } from "./ui.js";

// ---- the bootloader: the installer ------------------------------------------------------------------------------

export async function drawDfu() {
  let st;
  try {
    st = await app.bl.state();
  } catch (e) {
    return failed(e);
  }
  const last = st.boot.at(-1);
  const lastOk = last?.stage === "main loop";
  $("dfu-boot").textContent = last
    ? `our firmware's boot ${last.boot} reached “${last.stage}”${lastOk ? "" : ": it stopped there"}`
    : "none of our firmware logged: B&W's firmware, a new speaker, or an install erased the log";
  $("dfu-module").textContent = st.module;
  const rel = releases[0];
  const btn = (label, primary, f) => {
    const b = el("button", { textContent: label, className: primary ? "primary" : "" });
    b.onclick = f;
    return b;
  };
  const row = (...kids) => el("div", { className: "row" }, ...kids);
  const small = (textContent) => el("p", { className: "small", textContent });
  const noRelease = (what) =>
    el("p", { className: "warn", textContent: `No release is offered to this page: ${what}.` });
  let lead;
  const p = [];
  if (!last) {
    lead = "Ready for our firmware.";
    p.push(
      el(
        "ol",
        { className: "steps" },
        ...[
          "The module's boot image, the release's system in it: about 6 minutes.",
          "The main board's firmware, after a backup of what is there (a download, and a copy in this browser).",
          "The module installs its system into a slot and starts it: about a minute.",
        ].map((textContent) => el("li", { textContent })),
      ),
      small(
        "Keep the speaker plugged in and this tab in front. It ends without a network: the page shows where to add one.",
      ),
      rel?.mcu && rel?.system
        ? row(btn(`Install release ${rel.version}`, true, () => installAll(rel)))
        : noRelease("install from files under Advanced"),
    );
  } else if (lastOk) {
    lead = "Our firmware is installed, and waits here.";
    p.push(
      small("It was asked into the bootloader, or ON/OFF was held while it powered up."),
      row(
        btn("Start the firmware", true, startFirmware),
        rel?.mcu ? btn(`Install release ${rel.version}'s firmware`, false, () => installRelease(rel, "mcu")) : null,
      ),
    );
  } else {
    lead = `Our firmware's last start stopped early, at “${last.stage}”.`;
    p.push(
      small("Repair writes the firmware again (a backup first); a backup below puts back what was there before."),
      row(
        rel?.mcu
          ? btn(`Repair: release ${rel.version}'s firmware`, true, () => installRelease(rel, "mcu"))
          : noRelease("install from a file under Advanced"),
        btn("Start it anyway", false, startFirmware),
      ),
    );
  }
  $("dfu-lead").textContent = lead;
  $("dfu-primary").replaceChildren(...p);
  drawBackups($("dfu-backups"), restoreBackup);
  // the backups only when there are some (or the browser keeps none: it says why)
  backups()
    .then((l) => {
      $("dfu-kept").hidden = !l.length;
    })
    .catch(() => {
      $("dfu-kept").hidden = false;
    });
}

export async function startFirmware() {
  const r = await job("Starting the firmware", false, () =>
    app.bl.start().then((r) => (r.matches ? `${r.fw} runs.` : "It started.")),
  );
  if (!r) return;
  app.bl = null;
  await connect(false);
}

/// Our firmware on both boards from the bootloader (host/core's `install`), the release's three images.
export async function installAll(rel) {
  if (
    !(await ask(
      `Install release ${rel.version}?`,
      "Both boards get our firmware; what is on the main board is " +
        "backed up first (a download, and a copy in this browser). About 7 minutes; the browser may ask once for the firmware.",
      "Install",
    ))
  )
    return;
  const r = await job(`Install release ${rel.version}`, false, async () => {
    // with a boot image its rescue is the system (it installs itself); without one, the system image
    const bcd = rel.bcd ? await fetchImage(rel.bcd) : undefined;
    const [mcu, system] = [await fetchImage(rel.mcu), bcd ? undefined : await fetchImage(rel.system)];
    const r = await app.bl.install(bcd, rel.mcu.file, mcu, system);
    return `Done: MCU firmware ${r.fw}, system ${r.os} in slot ${r.slot.toUpperCase()}.`;
  });
  if (!r) return;
  app.bl = null;
  await connect(false);
  if (app.sp) document.querySelector("#known").scrollIntoView({ behavior: "smooth" });
}

export async function rollback() {
  if (
    !(await ask(
      "Back to B&W's software?",
      `${app.rbBcd.name} to the module, then ${app.rbMcu.name} to the main board (our firmware ` +
        "backed up first). About 7 minutes. Afterwards the speaker runs B&W's software, as from the factory, and this page " +
        "can't see it any more.",
      "Roll back",
    ))
  )
    return;
  const r = await job("Back to B&W's software", false, () =>
    app.bl
      .rollback(app.rbBcd.data, app.rbMcu.name, app.rbMcu.data)
      .then(() => "Done: the speaker starts B&W's software. Unplug it from the computer."),
  );
  if (r) {
    app.bl = null;
    show("welcome");
  }
}
// ---- software -----------------------------------------------------------------------------------------------------

let softwareDrawn = 0;
export function drawSoftware(b) {
  // the slots are the State record's: none while the module isn't up as our OS (starting, in BL2, B&W's software)
  const st = app.state,
    slot = names(app.S.Slot);
  const runs = st ? slot[st.slot] : null;
  const failed = ["A", "B", "the rescue"].filter((_, k) => (b.failed >> k) & 1);
  // a slot's stamp is "VERSION [SHA LENGTH]": the version says it
  const line = (s, stampv) =>
    `${s.toUpperCase()}: ${stampv?.split(" ")[0] || "empty"}${runs === s ? ", running" : ""}${slot[st.good] === s ? ", the good one" : ""}`;
  $("slots").textContent =
    (st ? [line("a", st.stamp_a), line("b", st.stamp_b)].join(" · ") : "not known while the module isn't up") +
    (runs === "none" ? " · the module runs its rescue" : "") +
    (b.next ? ` · the next boot tries ${slot[b.next].toUpperCase()}` : "") +
    (b.installing ? " · the rescue installs itself into a slot" : "") +
    (failed.length ? ` · failed: ${failed.join(", ")}` : "");
  const back = $("ways-back");
  back.replaceChildren();
  const drawn = ++softwareDrawn;
  const other = runs === "a" ? "b" : runs === "b" ? "a" : null;
  const usb = app.sp.link() === "usb"; // the slots and the MCU's backups are USB's (over the network: no going back)
  if (usb && other && st[`stamp_${other}`]) {
    const x = el("button", {
      className: "quiet",
      textContent: `Back to slot ${other.toUpperCase()} (${st[`stamp_${other}`].split(" ")[0]})`,
    });
    x.onclick = async () => {
      if (
        !(await ask(
          `Start slot ${other.toUpperCase()}?`,
          "The module restarts with the system in the other slot; it stays there if it comes up, else it comes back to this one. Sound stops for about half a minute.",
          "Restart",
        ))
      )
        return;
      act(() =>
        app.sp
          .call("Boot", { op: "TRY", slot: other.toUpperCase(), restart: true })
          .then(() => notice(`The module restarts on slot ${other.toUpperCase()}.`)),
      );
    };
    back.append(x);
  }
  backups()
    .then((l) => {
      if (!l.length || !usb || noDfu() || drawn !== softwareDrawn) return; // drawn again meanwhile: that one adds it
      const x = el("button", {
        className: "quiet",
        textContent: `Restore the MCU firmware ${l[0].holds} (backed up ${new Date(l[0].date).toLocaleDateString()})`,
      });
      x.onclick = () => restoreBackup(l[0]);
      back.append(x);
    })
    .catch(() => {});
}

/// The releases (images/index.json: `releases`, newest first, each with `version`, `date`, `notes` and its images
/// `mcu`, `system`, `bcd` as {file, version, size, sha256}; docs/web.md, Releases). The hosted page's come with it;
/// `zeppelin web` serves this computer's build as one release. Nothing is downloaded until it is installed.
export let releases = [];
/// ... and its text, as host/core's `upgrade` reads it (`Speaker.plan`, `Speaker.upgrade`).
let index = '{"releases":[]}';
export async function loadReleases() {
  try {
    const r = await fetch("images/index.json", { cache: "no-store" });
    const text = r.ok ? await r.text() : "";
    releases = text ? (JSON.parse(text).releases ?? []) : [];
    index = text || '{"releases":[]}';
  } catch {
    releases = [];
    index = '{"releases":[]}';
  }
  app.drawnFor = "";
  drawInstall();
  if (app.sp && app.info) drawReleases();
  if (app.bl) drawDfu();
}

/// The welcome view's Install: the release it puts on, and the Lightning model's form: an alpha, so only when a release
/// has its file and the person ticked that they'll try one.
export function drawInstall() {
  const rel = releases[0],
    fw = releases.find((r) => r.fw);
  $("install-release").textContent = rel
    ? `It installs release ${rel.version}${rel.date ? `, ${rel.date}` : ""}.${fw ? "" : " The Lightning model's file isn't in a release yet."}`
    : "No release is offered to this page: the install needs one.";
  // B&W's file and the address go any time (the way back); our release's only with one, and the alpha ticked
  $("zd1l-alpha").disabled = !fw;
  $("zd1l-install").disabled = !fw || !$("zd1l-alpha").checked;
}

/// A release's image, fetched and checked against the manifest's SHA-256.
export async function fetchImage(img) {
  const r = await fetch(`images/${img.file}`, { cache: "no-store" });
  if (!r.ok) throw new Error(`${img.file}: ${r.status} ${r.statusText}`);
  const data = new Uint8Array(await r.arrayBuffer());
  if (img.sha256) {
    const h = [...new Uint8Array(await crypto.subtle.digest("SHA-256", data))]
      .map((b) => b.toString(16).padStart(2, "0"))
      .join("");
    if (h !== img.sha256) throw new Error(`${img.file}: not the file the release lists (its SHA-256 differs)`);
  }
  return data;
}

/// Where a running version stands against the releases: its position in the list (versions are commits: they don't
/// order), -1 for a build the list doesn't have.
export const position = (running, kind) => (running ? releases.findIndex((r) => r[kind]?.version === running) : -1);

/// The main board takes no firmware over USB: B&W's bootloader on a Zeppelin Air with Lightning (and an A7) has no USB
/// DFU. Its firmware comes from the module's system instead (the MCU follows its OS), once a person at the speaker
/// allows it (ON/OFF held 5 s; docs/mcu/bootloader-hbl.md), and the module's boot image from B&W's updater
/// ([`BOOT_BY_IP`]). The MCU says which model it is (`Info.model`); a firmware older than that field said so when it
/// refused DFU (`app.noDfu`: that firmware's version, connection.js).
export const noDfu = () => ["zd1l", "a7"].includes(modelOf(app.info)) || (!!app.noDfu && app.noDfu === app.info?.fw);

/// Where a Lightning model's boot image comes from: B&W's updater, as at its first install (js/zd1l.js).
const BOOT_BY_IP =
  "On the Lightning model the module's boot image goes on through B&W's updater, as at the first install: unplug " +
  "the speaker from the mains, hold ON/OFF while plugging it in (its light goes white), connect it to the router with " +
  "an Ethernet cable, then the welcome view's Lightning install by its address. The settings stay. It can wait: the " +
  "system runs on the boot image it has.";

/// The banner on top: what there is to do, with the one button (none: it's for the person at the speaker).
function banner(title, text, label, f, notes) {
  const u = label ? el("button", { className: "primary", textContent: label }) : null;
  if (u) u.onclick = f;
  $("update").replaceChildren(
    el("i", { className: "lamp on" }),
    el(
      "div",
      { className: "banner-text" },
      el("strong", { textContent: title }),
      el("span", { className: "small", textContent: text }),
      notes
        ? el(
            "details",
            {},
            el("summary", { textContent: "What's new" }),
            el("p", { className: "small notes", textContent: notes }),
          )
        : null,
    ),
    u,
  );
  $("update").hidden = false;
}

/// What the module runs, for the releases' verdict: our OS from a slot, its rescue, BL2 with no image, B&W's software;
/// null while it starts (judged once it is up).
function moduleNow() {
  const ms = names(app.S.ModState)[app.info?.mod_state];
  if (ms === "ready") return app.info.mod_os?.split(" ")[2] === "rescue" ? "rescue" : "os";
  return ms === "bl2" || ms === "stock" ? ms : null;
}

/// This speaker refused DFU, on a firmware too old to say its model (`app.noDfu`: that firmware's version).
const dfuRefused = () => !!app.noDfu && app.noDfu === app.info?.fw;

/// The update to the latest release (host/core's `upgrade::outlook`, `Speaker.plan`): what is behind, the cheapest
/// plan without routes done by hand (each step in a sentence), what it leaves and how that could still get there.
/// Null while the module starts, or with no release.
function planFor() {
  try {
    return app.sp.plan(app.info, app.state ?? undefined, dfuRefused(), index);
  } catch {
    return null; // a firmware of another host protocol: its replies aren't this page's
  }
}

/// What a plan leaves, for a person: the Lightning model's by-hand route is the welcome view's install here.
const leftText = (left) =>
  left.how === "done" ? "" : left.how === "by-hand" ? `${left.what}: by hand. ${BOOT_BY_IP}` : left.says;

/// The banner on top for a speaker that isn't the release's: what is behind, the plan's one button, what it leaves.
/// The module on its rescue, in BL2 with no boot image, or on B&W's software: an install or an update that stopped
/// (the person away, the page closed), picked up from where it is.
function drawUpdate(rel, where, notes) {
  const p = planFor();
  if (!p?.behind) return false;
  const title =
    p.module === "bl2"
      ? "The module's boot image is missing"
      : p.module === "stock" || p.module === "rescue"
        ? "The install isn't finished"
        : `Release ${rel.version} is available`;
  const lead =
    p.module === "bl2"
      ? "The module stopped in its bootloader with no boot image to start: an update of it didn't finish."
      : p.module === "stock"
        ? "The module still runs B&W's software."
        : p.module === "rescue"
          ? "The module runs its rescue: it has no system in a slot yet."
          : where;
  const mins = Math.max(1, Math.round(p.secs / 60));
  const text = [lead, p.steps.length ? `About ${mins} minute${mins > 1 ? "s" : ""}.` : "", leftText(p.left)]
    .filter(Boolean)
    .join(" ");
  banner(
    title,
    text,
    p.steps.length ? (p.module === "os" ? `Update to ${rel.version}` : `Finish: install ${rel.version}`) : null,
    () => runPlan(rel),
    p.module === "os" ? notes : null,
  );
  return true;
}

/// Bring the speaker to `rel`, the latest release (host/core's `upgrade::run`, `Speaker.upgrade`: `zd1 upgrade` runs
/// the same): the plan read out and confirmed, then its first route, the speaker read again and the rest planned
/// again, until nothing is left that a route brings. The connection back after a run that ended it.
async function runPlan(rel) {
  const p = planFor();
  if (!p?.steps.length)
    return notice(
      p ? leftText(p.left) || "Nothing to do from here." : "The module is starting: its update once it is up.",
      "warn",
    );
  const said = p.steps.map((st) => st.says).join("; then ");
  const left = leftText(p.left);
  if (
    !(await ask(
      `Update to ${rel.version}?`,
      `${said[0].toUpperCase()}${said.slice(1)}. About ${Math.max(1, Math.round(p.secs / 60))} minutes; sound stops ` +
        "meanwhile." +
        // the bootloader's transfers run from this tab: a browser slows a tab in the background
        (p.steps.some((st) => ["relay", "install"].includes(st.route)) ? " Keep this tab in front." : "") +
        (left ? ` ${left}` : ""),
      "Update",
    ))
  )
    return;
  const sp = app.sp,
    net = sp.link() === "net",
    refused = dfuRefused();
  const r = await job(`Update to ${rel.version}`, false, async () => {
    const r = await sp.upgrade(index, (file) => fetchImage({ file }), refused, identity());
    if (r.noDfu) app.noDfu = app.info?.fw ?? null; // it refused DFU: the releases drawn for the module's way
    return r.stopped || r.left.how !== "by-hand" ? r.says : `Done: ${r.done.join(", ")}. ${leftText(r.left)}`;
  });
  if (app.sp !== sp) return r; // let go of meanwhile (Disconnect)
  if (!sp.ended) refresh(true);
  else {
    app.sp = null;
    const addr = localStorage.getItem("zd1.address");
    if (net && addr) await connectNet(addr);
    else await connect(false);
  }
  return r;
}

/// What the releases are drawn for: the versions running, and the boot image's once the module's State record is in.
export const drawnKey = () => `${app.info?.fw}|${app.info?.mod_os}|${app.info?.mod_state}|${moduleBoot()}`;

/// The boot image the module started from (the State record's `boot`: "" from before it had one), or undefined while
/// that isn't known: the module not up as our OS, or the record from before it last started (a new `os`).
function moduleBoot() {
  const st = app.state;
  if (names(app.S.ModState)[app.info?.mod_state] !== "ready" || !st || st.os !== app.info.mod_os) return undefined;
  return st.boot ?? "";
}

/// The release's boot image isn't the one the module started from (by its stub and kernel: `zd1.boot=`); false while
/// that isn't known (the module starting, no State record).
function bootBehind(rel) {
  const boot = moduleBoot();
  return !!rel.bcd?.version && boot !== undefined && boot !== rel.bcd.version;
}

export function drawReleases() {
  const fw = app.info?.fw,
    os = app.info?.mod_os?.split(" ")[1];
  app.drawnFor = drawnKey();
  const v = $("verdict");
  v.replaceChildren();
  $("update").hidden = true;
  const rel = releases[0];
  if (!rel) {
    v.append(
      el("p", { className: "small", textContent: "No release is offered to this page (installs from a file below)." }),
    );
  } else {
    const [pm, ps] = [position(fw, "mcu"), position(os, "system")];
    const module = moduleNow();
    // what is behind, each with where it stands: "the main board's firmware (2 releases behind)"
    const part = (p, what, running) =>
      p === 0
        ? null
        : `${what} (${p > 0 ? `${p} release${p > 1 ? "s" : ""} behind` : running ? `${running}, not a release` : "not ours"})`;
    const and = (l) => (l.length < 2 ? (l[0] ?? "") : `${l.slice(0, -1).join(", ")} and ${l.at(-1)}`);
    // the boot image: rewritten only when the release's stub or kernel differ from the ones the module started from
    // (bootBehind; module/os/assemble.py, payload)
    const boot = moduleBoot();
    const behind = bootBehind(rel);
    const updates = and(
      [
        rel.mcu && part(pm, "the main board's firmware", fw),
        rel.system && module === "os" && part(ps, "the module's system", os),
        behind && `the module's boot image${boot ? "" : " (from before boot images had a version)"}`,
      ].filter(Boolean),
    );
    const named = `release ${rel.version}${rel.date ? ` (${rel.date})` : ""}`;
    const where = updates ? `It updates ${updates}.` : "";
    // behind (or an install that stopped): the banner on top says so, with the plan's one button (host/core plan.rs)
    const shown = drawUpdate(rel, where, rel.notes);
    v.append(
      el("p", {
        textContent: !module
          ? `Latest: ${named}. The module is starting: what it runs is checked once it is up.`
          : module !== "os"
            ? "The install stopped on the way: the banner on top finishes it."
            : shown
              ? `Latest: ${named}. ${where}`
              : `Up to date: ${named}.`,
      }),
    );
    if (rel.notes) v.append(el("p", { className: "small notes", textContent: rel.notes }));
  }
  const rows = releases.slice(1).map((r) => {
    const row = el(
      "div",
      { className: "row item" },
      el("span", { textContent: `${r.version}${r.date ? `, ${r.date}` : ""}` }),
      el("span", { className: "grow" }),
    );
    if (r.notes) row.title = r.notes;
    for (const [kind, label] of [
      ["system", "its system"],
      ["mcu", "its MCU firmware"],
    ]) {
      if (!r[kind] || (kind === "mcu" && (app.sp?.link() === "net" || noDfu()))) continue; // the MCU's: USB DFU only
      const b = el("button", { className: "quiet", textContent: `Install ${label}` });
      b.onclick = () => installRelease(r, kind);
      row.append(b);
    }
    return row;
  });
  const d = el(
    "details",
    {},
    el("summary", { className: "small", textContent: `${rows.length} earlier release${rows.length === 1 ? "" : "s"}` }),
    ...rows,
  );
  $("builds").replaceChildren(...(rows.length ? [d] : []));
  $("builds").hidden = !rows.length;
}

export async function installRelease(rel, kind) {
  if (kind === "system" && app.sp.link() === "net") {
    if (!rel.signed)
      return notice(`Release ${rel.version} has no image signed for the network: install it over USB.`, "warn");
    kind = "signed";
  }
  let data;
  try {
    data = await fetchImage(rel[kind]);
  } catch (e) {
    return failed(e);
  }
  return kind === "mcu" ? installMcu(rel[kind].file, data) : installSystem(rel[kind].file, data);
}

export async function installSystem(name, data) {
  let i;
  try {
    i = imageInfo(name, data);
  } catch (e) {
    return failed(e);
  }
  const net = app.sp.link() === "net";
  if (net && i.kind !== "signed")
    return notice(`${name}: over the network a system must be signed (a release's .signed image).`, "warn");
  if (i.kind !== "system" && i.kind !== "signed")
    return notice(`${name} is not a system image (a gzip'd cpio).`, "warn");
  if (
    !(await ask(
      "Install the module's system?",
      `${name}: version ${i.version}, ${(i.size / 1048576).toFixed(1)} MB. It goes ` +
        "into the slot that doesn't run, then the module starts it once: kept if it comes up, else the old one comes back. " +
        "About a minute and a half; sound stops while the module restarts.",
      "Install",
    ))
  )
    return;
  await job(`System ${i.version}`, true, async () => {
    const r = await app.sp.updateSystem(data, true);
    return r.outcome === "running"
      ? `Done: slot ${r.slot.toUpperCase()} runs ${i.version}.`
      : r.outcome === "installed"
        ? `Installed in slot ${r.slot.toUpperCase()}.`
        : `Slot ${r.slot.toUpperCase()} didn't come up: the module is back on slot ${r.now.toUpperCase()}.`;
  });
  refresh(true);
}

/// MCU firmware from the running firmware or the bootloader: a .hex, the app region's .bin, or a backup (a download,
/// or one this browser kept).
export async function installMcu(name, data) {
  let i;
  try {
    i = imageInfo(name, data);
  } catch (e) {
    return failed(e);
  }
  if (i.kind !== "mcu" && i.kind !== "backup")
    return notice(`${name} is not MCU firmware (Intel HEX, the app region's .bin, or a backup).`, "warn");
  if (app.sp?.link() === "net")
    return notice("The main board's firmware goes over USB (over the network it follows its system).", "warn");
  if (app.sp && noDfu())
    return notice(
      "This speaker's main board takes no firmware over USB (B&W's bootloader on the Lightning model has none): it " +
        "comes from the module's system, which the update banner asks for.",
      "warn",
    );
  const from = i.kind === "backup" ? ` (the backup read ${new Date(i.when).toLocaleString()})` : "";
  if (
    !(await ask(
      "Install the MCU firmware?",
      `${name}${from}: ${i.version ?? "no version in it (B&W's firmware, or a backup of it)"}${i.built ? `, built ${i.built}` : ""}. ` +
        (app.bl ? "" : "The speaker restarts into its bootloader; ") +
        "this page saves a backup of the firmware on it (a download, and a copy in this browser) before anything is written, " +
        "then writes, checks and starts the new one. About 20 s; the browser may ask once for the bootloader or the firmware.",
      "Install",
    ))
  )
    return;
  const target = app.sp ?? app.bl;
  const r = await job(`MCU firmware ${i.version ?? ""}`, false, () =>
    target
      .flashMcu(name, data)
      .then((r) =>
        r.matches
          ? `Done: ${r.fw} runs.`
          : r.fw
            ? `It runs ${r.fw}, not the version just written.`
            : "Written and started.",
      ),
  );
  // done or not, this connection has ended (the flash took the speaker into its bootloader): whatever is on USB
  // now, the firmware or the bootloader, the page shows it
  app.sp = null;
  app.bl = null;
  await connect(false);
}
