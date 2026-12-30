// AniiLogs' part of the page: aLogs' theme, and installing, updating and opening the app. bridge.js (the maker's) talks to
// aLogs; what the launcher says is in src/main.rs (status). Every word of the card is here, by what the launcher says.
"use strict";

// The theme the player chose for aLogs: with each answer, and at once when they change it.
addEventListener("message", (event) => {
  const theme = event.data?.alogs === 1 && (event.data.theme || event.data.state?.theme);
  if (event.source !== parent || !theme?.colors) return;
  const root = document.documentElement.style;
  for (const [name, color] of Object.entries(theme.colors)) if (name.startsWith("--")) root.setProperty(name, color);
  root.colorScheme = theme.scheme === "light" ? "light" : "dark";
});

if (document.getElementById("app")) (() => {
  const $ = (id) => document.getElementById(id);
  const mb = (bytes) => `${Math.max(1, Math.round(bytes / 1e6))} MB`;
  const folder = (exe) => exe.replace(/[\\/][^\\/]*$/, "");
  const KEPT = "Your characters, poses, studios, designs and photos stay.";

  // an install under way, by its step
  const STEPS = {
    download: (j) => ["Downloading Mirrorsea Studio", `${mb(j.done)} of ${mb(j.total)}`],
    check: () => ["Checking the download", "Comparing it with the version aLogs approved."],
    unpack: () => ["Unpacking", "Every file is compared with Abzu's list."],
    close: () => ["Waiting for Mirrorsea Studio to close", "aLogs asked it to close, and it saves first. If it asks you something, answer it there. Nothing closes it by force."],
    swap: () => ["Putting the new version in its place", "Only a moment."],
  };
  // what went wrong (src/problem.rs CODES), and what to do
  const PROBLEMS = {
    offline: ["No connection to GitHub.", () => "Check your internet connection, then try again. What is downloaded already is kept."],
    server: ["GitHub doesn't hand out the file right now.", (d) => `Try again in a few minutes. (${d})`],
    checksum: ["The download isn't the file aLogs approved.", () => "It was deleted, and nothing was installed. Try again. If it happens again, tell AniiLogs."],
    disk_full: ["There isn't enough room on the drive.", (d) => `${d}. Free some space on the drive aLogs keeps its data on, then try again.`],
    blocked: ["Windows or your antivirus program took files of Mirrorsea Studio away.", () => "The app isn't signed, and some programs block that. Your antivirus program's history says what it did and why. If you decide to allow the app there, try again after."],
    no_access: ["Windows doesn't let aLogs write into the plug-in's folder.", (d) => d],
    in_use: ["A file of the installed version is still open.", () => "Close Mirrorsea Studio and windows that show its folder, then try again. The download is kept."],
    bad_download: ["The files in the download aren't the ones in Abzu's list.", (d) => `Nothing was installed. Please tell AniiLogs. (${d})`],
    disk: ["A file couldn't be read or written.", (d) => d],
    damaged: ["Files of Mirrorsea Studio are missing or changed.", () => "Often an antivirus program took them away. Repair downloads this version again."],
    not_found: ["Mirrorsea Studio isn't there.", (d) => d],
    start_failed: ["Mirrorsea Studio didn't start.", (d) => d],
    start_blocked: ["Windows or your antivirus program doesn't let Mirrorsea Studio start.", (d) => `The app isn't signed. Windows 11 with Smart App Control on starts no unsigned programs at all. (${d})`],
    inside_failed: ["Mirrorsea Studio couldn't be shown inside aLogs.", (d) => `It opens in a window of its own instead. To always have it that way, tick the box under the picture. (${d})`],
    app_info: ["This version of the plug-in can't install Mirrorsea Studio.", (d) => `An update of the plug-in will mend that. (${d})`],
  };

  // the card for what the launcher offers: [title, text, main button, [second button, its command], small print]
  function offered(st) {
    const { studio, app } = st;
    if (!app) return null;
    const size = mb(app.size), part = app.downloaded;
    const go = (word) => [part ? `Continue (${mb(part)} of ${size} are here)` : `${word} (${size})`, { command: "install" }];
    switch (st.offer) {
      case "install": return {
        title: "Install Mirrorsea Studio",
        text: `The studio is a program of its own, made by Abzu. aLogs downloads version ${app.version} from Abzu's releases on GitHub (${size}), checks every file and unpacks it (${mb(app.unpacked)}). It needs Aniimo installed on this PC, from Steam or with the publisher's launcher. At its first start it adds about 280 MB of copies of the game's shaders.`,
        main: go("Install"),
        note: "You have it already, in another folder? Name that folder in General Settings › Mirrorsea Studio.",
      };
      case "update": return {
        title: `Update available: ${app.version}`,
        text: `You have ${studio.version || "an older version"}. ${KEPT} If the studio is open, it is asked to close once everything is ready.`,
        main: go("Update"),
      };
      case "repair": return { title: "Repair Mirrorsea Studio", text: `Files of version ${app.version} are missing or changed. ${KEPT}`, main: go("Repair") };
      case "own_update": return {
        title: `Version ${app.version} is out`,
        text: `You installed Mirrorsea Studio yourself (${studio.version}, in ${folder(studio.path)}), so aLogs leaves that copy alone. To update it, open Abzu's newest installer.`,
        main: ["Open Abzu's download page", { command: "maker" }],
        second: studio.place === "settings" ? null : [`Install a second copy in aLogs (${size})`, { command: "install", beside: true }],
        note: studio.place === "settings" ? "" : "A second copy would be the one aLogs opens. It starts empty: what you made stays in your own copy and doesn't show there.",
      };
      default: return null;
    }
  }

  let pressed = 0;   // a button was pressed: until then, nothing new is offered
  let shown = "";
  function button(id, what) {
    $(id).hidden = !what;
    if (!what) return;
    $(id).textContent = what[0];
    $(id).onclick = () => tell(what[1]);
  }

  function card(st) {
    const p = st.problem, words = p && (PROBLEMS[p.code] || PROBLEMS.disk);
    const offer = offered(st);
    // the same again: nothing touched, so a button keeps the focus and a selected text stays
    const now = JSON.stringify([st.job, p, offer]);
    if (now === shown) return;
    shown = now;
    $("app").hidden = !(st.job || p || offer);
    $("app-wrong").hidden = !p || !!st.job;
    if (words) {
      $("app-wrong-what").textContent = words[0];
      const kept = st.offer === "update" && p.code !== "not_found" ? ` Version ${st.studio.version} is still there.` : "";
      $("app-wrong-do").textContent = ` ${words[1](p.detail)}${kept}`;
    }
    $("app-bar").hidden = !st.job?.total;
    if (st.job) {
      const [title, text] = st.job.stopping ? ["Stopping", "What is downloaded already is kept."] : (STEPS[st.job.step] || STEPS.swap)(st.job);
      $("app-title").textContent = title;
      $("app-text").textContent = text;
      if (st.job.total) { $("app-bar").max = st.job.total; $("app-bar").value = st.job.done; }
      $("app-note").textContent = st.job.step === "download" && !st.job.stopping ? "You can look at other pages of aLogs. After a minute away from this one the download pauses, and goes on when you come back and press Continue." : "";
      button("app-main", null);
      button("app-second", st.job.step === "swap" || st.job.stopping ? null : ["Stop", { command: "stop" }]);
      return;
    }
    $("app-title").textContent = offer?.title || "";
    $("app-text").textContent = offer?.text || "";
    $("app-note").textContent = offer?.note || "";
    button("app-main", offer?.main);
    button("app-second", offer?.second);
  }

  // ---- the studio inside aLogs. Its window is no part of this page (src/frame.rs): the page says where it belongs, and
  // whether it shows at all
  let wanted = true;       // the player looks at the studio, not at this page
  let inside = null;       // what the launcher says: "starting", "inside", "hangs", "full", or not inside
  let since = 0;           // when it started
  let moving = false;      // an update or something else is on its way
  let mouse = null;        // the mouse in aLogs' window and in this page: together they say where this page lies
  let seen = `${outerWidth} ${outerHeight}`;   // how large aLogs' window was when this page was last laid out
  let known = false;       // that was told once
  let measured = false;    // and once more after the last change of size
  let told = "";
  let live = true;         // this page is on the screen, not another one of aLogs

  const px = (v) => Math.round(v * devicePixelRatio);
  // (aLogs' window is the outer one for a page inside it)
  function tellPlace(again) {
    const shown = !!inside && wanted && live;
    const place = { shown, ...mouse, window: [outerWidth, outerHeight], scale: devicePixelRatio, size: [px(innerWidth), px(innerHeight)], top: px($("stage").getBoundingClientRect().top) };
    const now = JSON.stringify(shown ? place : { shown });
    if (now === told && !again) return;
    if (!shown && !told) return;   // never shown yet
    told = now;
    alogs.command("place", place).catch(() => { told = "?"; });
  }
  // nobody tells a page inside aLogs where it lies, but every movement of the mouse over it does
  addEventListener("pointermove", (e) => { if (!measured) measure(e); });
  addEventListener("pointerdown", measure, true);
  const windowSize = () => `${outerWidth} ${outerHeight}`;
  function measure(e) {
    if (seen !== windowSize()) return;   // in the middle of a change of size
    // (aLogs zooms its pages in a large window: the place on the screen doesn't count that, the one in the page does. So
    // the two go to the launcher as they are)
    mouse = { mouse: [e.screenX - screenX, e.screenY - screenY], on_page: [e.clientX * devicePixelRatio, e.clientY * devicePixelRatio] };
    known = measured = true;
    stage();
  }
  addEventListener("resize", () => { seen = windowSize(); mouse = null; measured = false; tellPlace(); });

  // Another page of aLogs is opened: this one hears nothing of it, only no picture is drawn any more. The clock is a
  // worker's, since a page nobody sees gets its own timers only once a second.
  let waiting = false, missed = 0;
  function beat() {
    seen = windowSize();
    if (!inside || !wanted) { missed = 0; live = true; return; }
    missed = waiting ? missed + 1 : 0;
    if (!waiting) { waiting = true; requestAnimationFrame(() => { waiting = false; if (!live) { live = true; measured = false; tellPlace(); } }); }
    if (live && missed >= 3) { live = false; tellPlace(); }
  }
  try {
    const clock = new Worker(URL.createObjectURL(new Blob(["setInterval(() => postMessage(0), 100)"], { type: "text/javascript" })));
    clock.onmessage = beat;
    clock.onerror = () => setInterval(beat, 100);
  } catch { setInterval(beat, 100); }

  function stage(st) {
    if (st) {
      const now = ["starting", "inside", "hangs", "full"].includes(st.inside) ? st.inside : null;
      if (now && !inside) since = Date.now();
      inside = now;
      $("in-dot").className = "dot" + (inside === "inside" ? " on" : " warn");
      const version = st.studio.version ? ` ${st.studio.version}` : "";
      $("in-state").textContent = st.job?.step === "close" ? "The update is ready. Mirrorsea Studio saves and closes; if it asks you something, answer it."
        : inside === "hangs" ? "Mirrorsea Studio doesn't answer at the moment. aLogs keeps working."
        : inside === "full" ? "The studio was switched to full screen, which doesn't fit here. Close it and open it again."
        : inside === "starting" ? "Starting…" : `Mirrorsea Studio${version} by Abzu`;
      $("in-page").textContent = st.job ? "Show the update" : "Back to its page";
      moving = !!st.job;
    }
    const slow = inside === "starting" && Date.now() - since >= 45000;
    // the studio has the whole page (the owner, 29 Dec 2026); the bar is there only when the player has to do something
    $("bar").hidden = !(slow || moving || inside === "hangs" || inside === "full");
    const on = !!inside && wanted;
    $("inside").hidden = !on;
    document.body.classList.toggle("studio", on);
    $("in-text").textContent = inside === "starting"
      ? !slow ? "Starting Mirrorsea Studio… The first start takes longer: it copies about 280 MB of the game's shaders."
        : "Still nothing to see? Close Mirrorsea Studio, then tick “in a window of its own” on the page and open it again."
      : known ? "" : "Move the mouse over this page once, so aLogs knows where to show Mirrorsea Studio.";
    tellPlace();
  }
  $("in-page").onclick = () => { wanted = false; stage(); shown = ""; refresh(); };
  $("in-close").onclick = () => { $("in-state").textContent = "Closing…"; tell({ command: "close" }); };
  $("own").onchange = async () => {
    try { await alogs.save({ own_window: $("own").checked }); } catch (e) { $("err").textContent = String(e.message || e); }
  };

  let launcher = false;
  function show(s) {
    const st = s.status, studio = st?.studio;
    if (st && !launcher) tellPlace(!!told);   // a launcher that has just started knows nothing
    launcher = !!st;
    if (document.activeElement !== $("own")) $("own").checked = !!s.settings?.own_window;
    // (without a launcher nobody says; the studio itself stays as it is, unless the plug-in is off)
    if (st || !s.running) stage(st || { studio: {} });
    $("ver").textContent = `${s.version}${st ? ` (launcher ${st.launcher})` : ""}`;
    $("dot").className = "dot" + (studio?.running ? " on" : studio && !studio.found ? " warn" : "");
    if (!st) {
      $("state").textContent = s.running ? "Starting…" : "Not running. Is it switched on in aLogs?";
      $("open").disabled = true;
      $("app").hidden = true;
      shown = "";
      return;
    }
    card(st);
    $("path").textContent = studio.path + (studio.found ? "" : " (not there yet)");
    $("mine").textContent = studio.place === "data" || !studio.found ? `${st.data}\\studio` : "in the folder that copy uses";
    $("last").textContent = st.last || "–";
    const moving = ["close", "swap"].includes(st.job?.step);
    // (while an update waits for it to close, it may be asking the player something: showing it must work)
    $("open").disabled = !studio.found || (moving && !studio.running) || Date.now() < pressed;
    $("open").textContent = studio.running ? "Show Mirrorsea Studio" : "Open Mirrorsea Studio";
    const version = studio.version ? ` (${studio.version})` : "";
    $("state").textContent = !studio.found ? "Not installed yet" : studio.running ? `Open${version}` : `Ready${version}`;
  }

  let timer = 0;
  async function refresh() {
    clearTimeout(timer);
    let wait = 1500;
    try {
      const s = await alogs.state();
      show(s);
      if (s.status?.job || Date.now() < pressed) wait = 300;
    } catch (e) { $("state").textContent = `Not inside aLogs (${e.message || e})`; }
    clearTimeout(timer);
    timer = setTimeout(refresh, wait);
  }

  async function tell({ command, ...more }) {
    pressed = Date.now() + 1500;
    $("err").textContent = "";
    try { await alogs.command(command, more); } catch (e) { $("err").textContent = String(e.message || e); }
    refresh();
  }
  $("open").onclick = () => {
    wanted = true;
    if (inside) return stage();
    $("open").disabled = true; $("state").textContent = "Opening…"; tell({ command: "open" });
  };
  refresh();
})();
