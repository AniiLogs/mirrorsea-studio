# Mirrorsea Studio in aLogs

[Mirrorsea Studio](https://github.com/FishboyAbzu/mirrorsea-studio) is made by Abzu, closed source and unsigned. This
fork is its plug-in for [aLogs](https://github.com/AniiLogs/aLogs): the page in aLogs, and the program behind it that
installs, updates and opens the studio. **The app is never in this repository or in a release of it.** It comes from
Abzu's releases.

| | |
| --- | --- |
| `app.json` | the one version of the app this version of the plug-in installs: its address, size, sha256, and every file with size and sha256 |
| `src/` | the launcher (Rust), and `prepare`, which makes and checks a new version |
| `page/alogs.js`, `page/alogs.css` | installing on the page, and aLogs' theme |
| `tests/`, `examples/` | a made-up release on this PC, a stand-in for the app, and one for aLogs to look at the page |
| `launcher/`, `installer/`, the rest of `page/` | Abzu's, kept as they are so changes merge easily. The Go launcher and the installer aren't built here |

## What it does on a player's PC

- **Downloads** only when the player presses Install, Update or Repair, only what `app.json` names, and only from
  `github.com/FishboyAbzu/mirrorsea-studio/releases`. aLogs checks the plug-in's files against its approved release, so
  `app.json` is approved with it: nothing that wasn't approved is downloaded or run.
- **Writes** into its data folder, `%LOCALAPPDATA%\aLogs\plugin-data\mirrorsea`: `app` (the studio), `studio` (what the
  player makes; no install or update touches it), `download`, `launcher.log`, `hosted` (its status, for the page).
- **Sends** nothing. What the studio itself reads and writes: README.md.
- An update: download (it goes on where it stopped), check size and sha256, unpack to `app.new` and compare each file,
  ask the studio to close and wait until it has, `app` to `app.old`, `app.new` to `app`, check again. If anything fails,
  the old version is back in its place, at the latest at the next start: until the new one is checked, the file
  `app.unproven` says that `app.old` is the good one. The studio is never ended by force.
- A copy the player installed is used as it is, and never changed. A second one beside it only when they ask for it.

## Inside aLogs' window

The studio shows inside aLogs, over the plug-in's page; "in a window of its own" is a box on that page
(`own_window` in `settings.json`), and what happens when showing it inside doesn't work.

- **Never on aLogs' own window.** `mirrorsea-launcher.exe --frame` (`src/frame.rs`) opens a borderless window of its own,
  starts the studio in it with Unity's switch `-parentHWND`, and keeps it over the page. As a child of aLogs' window a
  studio that hangs would freeze aLogs, and closing aLogs would destroy its window before it can save.
- It follows aLogs by itself: moved, resized, minimised, in the tray. When aLogs ends, it asks the studio to close; if that
  takes longer, the frame becomes an ordinary window, so a question can be answered.
- It stays as long as the studio runs, also when the launcher stops (a minute after the page is left). The studio is asked
  to close when the launcher is gone for a minute although the page is open, and when the plug-in is switched off or
  unloaded (aLogs' `settings.json`).
- **Nothing that ends the launcher ends the studio.** aLogs and its installer end a plug-in with every program it started, so
  the launcher starts others through a second copy of itself that is gone at once (`--start`).
- The frame's window and the studio's share their input, so only the frame's own thread moves and hides it, and only the
  other thread asks the studio for something. Otherwise a studio that hangs would keep it from being hidden.
- **The page says where** (`page/alogs.js`): the command `place` with `shown`, `size` and `top` (the bar above the studio, there only
  when the player has to do something) in pixels of the screen, `scale` (how many of them one of the page's units has: Windows' scaling times aLogs' own zoom), and
  `mouse` with `on_page`, the mouse in aLogs' window and in the page, which together say where the page lies, and `window`,
  how large aLogs' window was when the page measured that. That another
  page of aLogs was opened it only notices because nothing is drawn any more, after about 0.4 s.
- **Windowed while it is inside** (`src/windowed.rs`). The studio has a window mode of its own; in full screen it makes itself
  as large as the screen and refuses every other size, so only its corner would show. It has no switch for it, so the frame
  sets its saved mode (`windowMode_h2569352074` in `HKCU\Software\Abzu\Mirrorsea Studio`) before it starts, and puts the
  player's back once it has closed; `window-mode.json` in the plug-in's data keeps it meanwhile. If the name changes in a
  later version, or the player switches to full screen while it is inside, `inside` says "full" and the page what to do.
- Whatever aLogs draws over the page itself (a dialog) lies under the studio.

- `"full_page"` in `plugin.json` gives it everything right of aLogs' sidebar, and a light there instead of a switch
  (from aLogs 0.1.50 on, which `min_alogs` asks for). The light follows the
  program named in `hosted\app.json`, which the launcher leaves there when it stops.

## Commands and status

It takes the commands `open`, `close`, `install` (`"beside": true`: although there is a copy of the player's own),
`stop` (an install), `maker` (opens Abzu's releases in the browser) and `quit`. `hosted\status.json` is the Go launcher's,
with `app`, `offer`, `job`, `problem` and `inside` ("starting", "inside", "hangs", "full", "closing", "alone" or null) added (`src/main.rs`, `status`).

## Versions

The plug-in has the app's version number. For a repair of the plug-in alone, raise the last number of `plugin.json`'s
version by one and write a section in `CHANGELOG.md`; the next app version then takes the number after it if its own
isn't higher.

1. **New app version** (`.github/workflows/new-app-version.yml`) looks at Abzu's releases every three hours. For a new
   version it writes `app.json`, the version and the patch notes on the branch `new-app-version`, checks the app's zip
   against its list and with Windows' antivirus, and makes a **draft** release with the plug-in's zip. Its switch
   `PUBLISH_BY_ITSELF` is off.
2. The owner says yes. Then **Publish** (Actions › Publish › Run workflow, with the version) moves `main` to that version
   and publishes the draft. Every player's aLogs offers it within about 15 minutes. (The very first release: up to an hour
   more, as aLogs remembers that long that there was none.)
3. On the page, "Update available" then offers the app's new version.

**Taking a version back.** A published version can't be replaced. Better: a newer one, which every player is offered within
about 15 minutes. For something harmful, the owner blocks it in aLogs' signed list on their PC (`cargo xtask plugin-block
mirrorsea <version>`, or `"*"` for all of them, then the upload it names): it stops running at every player's next check.
Setting the release back to a draft only keeps it from new players. The studio in the player's data folder, and what they
made, stay in every case.

A push to `main` with a version that isn't published makes a draft the same way, in place of an earlier one.

A release's tag must be new here. This fork came with Abzu's tags `v1.0.1871` and `v1.0.1955`, which name commits without
our files; the plug-in's first version is 1.0.1957, so neither is in the way. Don't push Abzu's tags here
(`git push --tags`).

GitHub turns schedules off in forks: enable "New app version" once under Actions, and again if GitHub turns it off after
60 days without a change here.

## Taking over Abzu's changes

```
git remote add upstream https://github.com/FishboyAbzu/mirrorsea-studio
git fetch upstream
git merge upstream/main
```

Merge it with a merge commit, not squashed, or Git shows the same changes again the next time. `plugin.json`'s version and
`CHANGELOG.md` stay ours. If `launcher/` changed, bring the change into `src/` too: places, switches and commands must be
the same.

## Trying it

```
cargo test --features trial
cargo build --features trial --bins --examples
cargo run --features trial --example alogs
```

The last one shows the page at http://127.0.0.1:47700/ with the real launcher and a made-up release
(`examples/alogs.rs` says how to make it fail). `trial` only allows a release on this PC; the program players get is built
without it.
