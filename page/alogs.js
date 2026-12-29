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
        text: `The studio is a program of its own, made by Abzu. aLogs downloads version ${app.version} from Abzu's releases on GitHub (${size}), checks every file and unpacks it (${mb(app.unpacked)}). It needs Aniimo installed on this PC. At its first start it adds about 280 MB of copies of the game's shaders.`,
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

  function show(s) {
    const st = s.status, studio = st?.studio;
    $("ver").textContent = `${s.version}${st ? ` (launcher ${st.launcher})` : ""}`;
    $("dot").className = "dot" + (studio?.running ? " on" : studio && !studio.found ? " warn" : "");
    if (!st) {
      $("state").textContent = s.running ? "Starting…" : "Not running. Is its switch in aLogs' sidebar on?";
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
  $("open").onclick = () => { $("open").disabled = true; $("state").textContent = "Opening…"; tell({ command: "open" }); };
  refresh();
})();
