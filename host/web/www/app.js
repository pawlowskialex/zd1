// The page: what the speaker shows and the controls (docs/web.md: three views, by what USB shows). Every operation on
// the speaker is host/core's, through the WebAssembly in pkg/ (host/web); the modules in js/ ask the browser for the
// device, keep the backups and draw. This one starts it and wires the controls.

import "./js/zd-speaker.js";
import { act, connect, connectNet, op, reachAgain, show } from "./js/connection.js";
import { consoleInit } from "./js/console.js";
import { report } from "./js/diagnostics.js";
import { host } from "./js/host.js";
import { joinForm, joinWatch, scan } from "./js/network.js";
import { app } from "./js/shared.js";
import { drawInstall, installMcu, installSystem, loadReleases, rollback, startFirmware } from "./js/software.js";
import { refresh } from "./js/speaker.js";
import { watchSpeakers } from "./js/speakers.js";
import { $, ask, download, fill, names, notice, readFile, stamp, watchEdits } from "./js/ui.js";
import { findUpdater, installZd1l, lookHere } from "./js/zd1l.js";
import init, { bassPreset, bassText, spec } from "./pkg/zd1_web.js";

// ---- wiring -------------------------------------------------------------------------------------------------------

async function main() {
  await init();
  app.S = spec();
  $("proto").textContent = app.S.proto;
  $("net-addr").value = localStorage.getItem("zd1.address") ?? "";
  $("net-form").onsubmit = (e) => {
    e.preventDefault();
    op(() => connectNet($("net-addr").value));
  };
  $("zd1l-alpha").onchange = drawInstall;
  $("zd1l-form").onsubmit = (e) => {
    e.preventDefault();
    installZd1l($("zd1l-addr").value);
  };
  $("zd1l-file").onchange = async () => {
    const f = await readFile($("zd1l-file"));
    if (f) installZd1l($("zd1l-addr").value, f);
  };
  $("zd1l-addr").onchange = lookHere;
  $("zd1l-find").onclick = findUpdater;
  hostTexts();
  $("disconnect").onclick = () => {
    // close, not free(): free() throws while a call is under way (the page polls: one mostly is) and leaves the page
    // holding a dead object; the objects go with the last reference
    app.sp?.close();
    app.sp = app.bl = null;
    show("welcome");
  };
  if (navigator.usb) usbEvents();
  else {
    $("nousb").hidden = false;
    $("connect").disabled = $("connect-dfu").disabled = true;
  }
  wire();
  watchEdits($("name-form"), $("addr"), $("receivers"));
  consoleInit();
  loadReleases();
  watchSpeakers();
  if (navigator.usb) await connect(false);
}

/// What the welcome says where the host does more than a browser (js/host.js): no chooser, the network reached
/// directly, the updater looked for.
function hostTexts() {
  if (host.granted) {
    $("usb-hint").textContent = "or just plug it in: it connects by itself";
    $("dfu-step").textContent =
      "It connects by itself (or Connect): the page installs from its bootloader, in about 7 minutes.";
  }
  if (host.lan)
    $("net-how").textContent =
      "The Network panel shows the speaker's address once connected over USB; one whose AirPlay is on is listed " +
      "above by itself.";
  if (host.networks) {
    $("zd1l-find").hidden = false;
    $("zd1l-step").textContent = "Find it (or the address from the router's list)";
  }
}

/// The speaker coming and going on USB.
function usbEvents() {
  $("connect").onclick = () => connect(true);
  $("connect-dfu").onclick = () => connect(true);
  navigator.usb.addEventListener("connect", () => {
    if (!app.sp && !app.bl && !app.busy) connect(false);
  });
  navigator.usb.addEventListener("disconnect", (e) => {
    if (app.sp?.link() === "net") return;
    if (app.busy) return; // a flow restarts the device itself
    if (app.sp && e.device.productId === app.S.usb.pid) {
      app.sp = null;
      show("welcome");
      notice("The speaker left USB.");
    }
    if (app.bl && e.device.productId === app.S.usb.dfuPid) {
      app.bl = null;
      show("welcome");
      notice("The speaker's bootloader left USB.");
    }
  });
}

/// The controls.
function wire() {
  $("dfu-start").onclick = startFirmware;
  $("grant-ok").onclick = async () => {
    const g = $("grant");
    try {
      await navigator.usb.requestDevice({ filters: [{ vendorId: +g.dataset.vid, productId: +g.dataset.pid }] });
    } catch {}
    g.close();
  };
  $("press-giveup").onclick = () => {
    $("press").close();
    app.cancel = true; // the page asks again until a press, or this
    notice("Gave up waiting for ON/OFF: the speaker refuses the change in a few seconds.");
  };
  $("job-cancel").onclick = () => {
    app.cancel = true;
  };
  $("job-close").onclick = () => {
    $("job").hidden = true;
  };
  // the bass slider is stock's menu, -3 .. +1; the MCU takes its preset
  const shown = { volume: (v) => v, bass: (v) => bassText(bassPreset(+v)) };
  for (const id of ["volume", "bass"]) {
    $(id).oninput = () => {
      $(`${id}-out`).textContent = shown[id]($(id).value);
      fill($(id));
    };
    $(id).onchange = () =>
      act(() => app.sp.call("Volume", { volume: +$("volume").value, bass: bassPreset(+$("bass").value) }), false);
  }
  $("name-form").onsubmit = (e) => {
    e.preventDefault();
    act(() => app.sp.setSetting("name", $("name").value.trim()));
  };
  $("scan").onclick = () => {
    $("join-form").hidden = true;
    op(scan);
  };
  $("hidden-net").onclick = () => {
    $("scan-list").hidden = true;
    joinForm(null, false);
  };
  $("join-cancel").onclick = () => {
    $("join-form").hidden = true;
  };
  $("open").onchange = () => {
    $("pass-row").hidden = $("open").checked;
    $("pass").required = !$("open").checked;
  };
  $("join-form").onsubmit = (e) => {
    e.preventDefault();
    const ssid = $("ssid").value,
      pass = $("open").checked ? undefined : $("pass").value;
    act(async () => {
      await app.sp.joinWifi(ssid, pass);
      $("pass").value = "";
      $("join-form").hidden = true;
      $("scan-list").hidden = true;
      notice(`${ssid} added: the speaker joins it now.`);
      await reachAgain();
      joinWatch(ssid);
    });
  };
  $("wifi-toggle").onclick = () =>
    act(async () => {
      await (names(app.S.NetMode)[app.state.wifi_mode] === "off"
        ? app.sp.setSetting("wifi.mode", "dhcp")
        : app.sp.wifiOff());
      await reachAgain();
    });
  $("auto-switch").onchange = () => act(() => app.sp.call("Prefs", { auto_switch: $("auto-switch").checked }), false);
  $("amp").onchange = () => act(() => app.sp.call("Amp", { allow: $("amp").value === "auto", keep: true }), false);
  $("amp-idle").onchange = () => act(() => app.sp.call("Prefs", { amp_idle_s: +$("amp-idle").value * 60 }), false);
  $("vol-cap").onchange = () => act(() => app.sp.call("Prefs", { volume_cap: +$("vol-cap").value }), false);
  $("export").onclick = () =>
    op(async () =>
      download(
        `zd1-settings-${stamp()}.txt`,
        new Blob(
          [
            `# zd1 settings, ${new Date().toISOString()} (the Wi-Fi networks' keys stay on the speaker)\n${await app.sp.exportSettings()}`,
          ],
          { type: "text/plain" },
        ),
      ),
    );
  $("import").onchange = async () => {
    const f = await readFile($("import"));
    if (f)
      act(async () => {
        notice(`${await app.sp.importSettings(new TextDecoder().decode(f.data))} settings written.`, "ok");
        await reachAgain();
      });
  };
  $("reset-settings").onclick = async () => {
    if (
      await ask(
        "Settings to their defaults?",
        "The name, the addresses, the receivers and their options go back to the defaults. The Wi-Fi networks and AirPlay's pairings stay.",
        "Reset",
      )
    )
      act(async () => {
        await app.sp.setSetting("reset", "settings");
        notice("The settings are back to their defaults.", "ok");
        await reachAgain();
      });
  };
  $("reset-all").onclick = async () => {
    if (
      await ask(
        "Everything as from the factory?",
        "Every setting, the known Wi-Fi networks and AirPlay's pairings are deleted: the speaker leaves its network. The software stays.",
        "Reset everything",
      )
    )
      act(async () => {
        await app.sp.setSetting("reset", "all");
        notice("Everything is back to the defaults: add a network to put the speaker on one.", "ok");
        await reachAgain();
      });
  };
  for (const [id, f] of [
    ["system-file", installSystem],
    ["mcu-file", installMcu],
    ["dfu-file", installMcu],
  ]) {
    $(id).onchange = async () => {
      const x = await readFile($(id));
      if (x) f(x.name, x.data);
    };
  }
  const rbReady = () => {
    $("rb-go").disabled = !(app.rbBcd && app.rbMcu);
  };
  $("rb-bcd").onchange = async () => {
    app.rbBcd = await readFile($("rb-bcd"));
    $("rb-bcd-name").textContent = app.rbBcd?.name ?? "";
    rbReady();
  };
  $("rb-mcu").onchange = async () => {
    app.rbMcu = await readFile($("rb-mcu"));
    $("rb-mcu-name").textContent = app.rbMcu?.name ?? "";
    rbReady();
  };
  $("rb-go").onclick = rollback;
  $("report").onclick = report;
  $("log-clear").onclick = () => {
    $("log").textContent = "";
  };
  setInterval(() => {
    if (app.sp && !app.busy) app.sp.poll().catch(() => {});
  }, 500);
  setInterval(() => refresh(false), 2000);
  setInterval(() => refresh(true), 10000);
}

main();
