// The speaker at a glance: the state line, the sources, volume and bass, Behaviour and Advanced.
import { ampSentence, bassLevel, bassText, gateSentence } from "../pkg/zd1_web.js";
import { act, show } from "./connection.js";
import { drawDiag } from "./diagnostics.js";
import { hero } from "./hero.js";
import { lampOf, ledLook } from "./led.js";
import { drawSettings } from "./network.js";
import { app } from "./shared.js";
import { drawnKey, drawReleases, drawSoftware } from "./software.js";
import { $, ask, el, fill, names, notice, segmented } from "./ui.js";

// ---- the state ----------------------------------------------------------------------------------------------------

export const SRC = () => names(app.S.Source),
  PLAYER = () => names(app.S.Player);
/// What the status line calls a source or a receiver.
const NAME = {
  usb: "USB",
  aux: "AUX",
  wifi: "The network",
  ipod: "The dock",
  airplay: "AirPlay",
  spotify: "Spotify Connect",
  snapcast: "Snapcast",
  other: "An app",
};
/// What the page calls each model (the host link's `Model`, as the MCU firmware tells it).
const MODEL = {
  zd1: "Zeppelin Air",
  zd1l: "Zeppelin Air with Lightning",
  a7: "A7",
};
export const modelOf = (i) => names(app.S.Model)[i?.model];

export const RECEIVERS = [
  ["airplay", "AirPlay"],
  ["spotify", "Spotify Connect"],
  ["snapcast", "Snapcast"],
];

/// Read the speaker and draw it; `all`: the module's state and the software too. Between operations, or as the last
/// step of one (`within`, connection.js `act`); one an operation overtook draws nothing, the operation draws after it.
export async function refresh(all, within = false) {
  const sp = app.sp; // the speaker it reads: Disconnect (or another connected since) leaves its answers undrawn
  const overtaken = () => (app.busy && !within) || app.sp !== sp;
  if (!sp || overtaken()) return;
  try {
    const info = await sp.call("Info", {});
    const diag = await sp.call("Diag", {});
    let more = null;
    if (all) {
      // the State record only from a module up as our OS (booting, in BL2 or on the stock software it has none)
      const state = moduleUp(info) ? await sp.state() : null;
      more = {
        state,
        known: state ? await sp.list("Networks").catch(() => []) : [],
        boot: await sp.call("BootState", {}),
        controllers: sp.link() === "net" ? await sp.list("Controllers").catch(() => []) : null,
      };
    }
    if (overtaken()) return;
    app.info = info;
    if (more) {
      app.state = more.state;
      app.known = more.known;
      if (app.state) drawSettings();
      drawSoftware(more.boot);
      if (more.controllers) drawControllers(more.controllers);
    }
    drawDiag(diag);
    app.led = diag.led;
    draw();
  } catch (e) {
    if (app.sp !== sp) return;
    // USB: the speaker left it. The network: its connection closed (the speaker restarted, left the network); while
    // an operation runs that may be its doing (reachAgain connects again), so only between them.
    const net = sp.link() === "net";
    if (e?.code === "GONE" && !(net && app.busy)) {
      sp.close();
      app.sp = null;
      show("welcome");
      if (net) notice("The connection to the speaker over the network ended: connect again (the list above).", "warn");
    }
  }
}

/// The module up as our OS: what the Network and Receivers sections are about.
const moduleUp = (i = app.info) => names(app.S.ModState)[i?.mod_state] === "ready";

export function draw() {
  $("network-panel").hidden = $("receivers-panel").hidden = !moduleUp() || !app.state;
  const i = app.info,
    src = SRC()[i.source],
    player = PLAYER()[i.player];
  const playing = i.state === app.S.SysState.RUN;
  // Info's player is the module's receiver in front, kept while another source plays: it names the source on Wi-Fi only
  const what = src === "wifi" && player !== "none" ? player : src;
  hero({
    mode: "app",
    title: app.state?.name || i.mod_name || "Zeppelin Air",
    status:
      i.state === app.S.SysState.STANDBY
        ? "Standby"
        : i.state === app.S.SysState.ERROR
          ? "A protection tripped"
          : `${NAME[what] ?? what} · volume ${i.volume}`,
    ...ledLook(app.led ?? 0, i.player),
    vol: i.volume / 71,
  });
  const cur = !playing ? "standby" : what;
  // Network: the module with no receiver in front, waiting for a sender. Once one has a sender it is listed itself,
  // and choosing the network would only bring it back to the front (as ON/OFF's cycle, which lists the receivers).
  const receivers = RECEIVERS.filter(([k]) => (i.players_on >> app.S.Player[k.toUpperCase()]) & 1);
  const choices = [
    ["usb", "USB"],
    ["aux", "AUX"],
    ...(receivers.length === 0 || cur === "wifi" ? [["wifi", "Network"]] : []),
    ...receivers,
    ["standby", "Standby"],
  ];
  segmented(
    $("sources"),
    choices.map(([k, label]) => [k, label, lampOf(k)]),
    cur,
    (k) => act(() => app.sp.play(k), false),
  );
  $("volume").max = i.volume_cap || 71; // the one limit: the slider stops there
  if (document.activeElement !== $("volume")) $("volume").value = i.volume;
  if (document.activeElement !== $("bass")) $("bass").value = bassLevel(i.bass);
  fill($("volume"));
  fill($("bass"));
  $("volume-out").textContent = i.volume;
  $("bass-out").textContent = bassText(i.bass);
  $("now").textContent = `The amp is ${ampSentence(i)}.`;
  drawBehaviour();
  drawAdvanced();
  $("model").textContent =
    MODEL[modelOf(i)] ??
    (i.hbl_hwid
      ? `not one this firmware knows (its bootloader says HWID 0x${i.hbl_hwid.toString(16).toUpperCase()})`
      : "not reported by this firmware (older than that)");
  $("fw").textContent = `${i.fw}${i.built ? `, built ${i.built}` : ""}`;
  const ms = names(app.S.ModState)[i.mod_state];
  $("os").textContent =
    ms === "stock"
      ? "B&W's software (not ours): the module is no source. The banner on top installs ours, or restore the main board's backup."
      : ms === "mismatch"
        ? `${i.mod_os}: its link protocol is ${i.mod_proto}, this firmware's ${i.link_proto}: update one of them`
        : i.mod_os || `not running our OS (${ms})`;
  if (app.drawnFor !== drawnKey()) drawReleases();
}
// ---- behaviour and advanced ---------------------------------------------------------------------------------------

export const IDLE = [1, 2, 5, 10, 15, 20, 30];

export function drawBehaviour() {
  const i = app.info;
  if (document.activeElement !== $("auto-switch")) $("auto-switch").checked = i.auto_switch;
  $("amp").value = i.amp_auto ? "auto" : "deny";
  $("amp-now").textContent = i.amp_allowed ? "" : ampSentence(i);
  const min = Math.round(i.amp_idle_s / 60) || 5;
  if ($("amp-idle").options.length === 0 || ![...$("amp-idle").options].some((o) => +o.value === min)) {
    $("amp-idle").replaceChildren(
      ...[...new Set([...IDLE, min])]
        .sort((a, b) => a - b)
        .map((m) => el("option", { value: m, textContent: `${m} min` })),
    );
  }
  if (document.activeElement !== $("amp-idle")) $("amp-idle").value = min;
  if ($("vol-cap").options.length === 0) {
    $("vol-cap").replaceChildren(
      ...Array.from({ length: 71 }, (_, k) =>
        el("option", { value: k + 1, textContent: `${k + 1} of 71${k + 1 === 71 ? " (the default)" : ""}` }),
      ),
    );
  }
  if (document.activeElement !== $("vol-cap")) $("vol-cap").value = i.volume_cap || 71;
}

/// Over the network: the browsers and computers paired with the speaker, each with Forget (this one too: it pairs again
/// with a press).
function drawControllers(list) {
  $("controllers").replaceChildren(
    ...list.map((c) => {
      const f = el("button", { className: "quiet", textContent: "Forget" });
      f.onclick = async () => {
        if (
          await ask(
            `Forget “${c.name}”?`,
            "It no longer reaches the speaker over the network until it pairs again, with a press of ON/OFF.",
            "Forget",
          )
        )
          act(() => app.sp.setSetting("net.forget", c.id));
      };
      return el(
        "div",
        { className: "row item" },
        el("span", { textContent: c.name || c.id }),
        el("span", { className: "small grow", textContent: c.since ? `since ${c.since} UTC` : "" }),
        f,
      );
    }),
  );
}

export function drawAdvanced() {
  const i = app.info;
  const dbg = names(app.S.Debug);
  segmented(
    $("debug"),
    [
      ["default", "The image's"],
      ["on", "On"],
      ["off", "Off"],
    ],
    dbg[i.debug],
    (k) => act(() => app.sp.call("Debug", { mode: k.toUpperCase() }), false),
  );
  const g = names(app.S.Gate)[i.gate];
  $("gate-now").textContent = gateSentence(i);
  $("gate-btn").textContent = g === "open" ? "Ask for a press again" : "Open for good";
  $("gate-btn").onclick = () => act(() => app.sp.call("Lock", { open: g !== "open" }), false);
}
