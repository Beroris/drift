<img src="assets/icon.svg" width="96" height="96" alt="">

# Drift

A light web browser for Windows with its tabs down the side. It runs on the browser engine
Windows already has, so the download is a few megabytes and your Chrome extensions still work.
There's a Mac version too, on the engine in Safari: see [On a Mac](#on-a-mac).

## Install

Get `Drift-<version>-Setup.exe` from the [latest release](https://github.com/Beroris/drift/releases/latest)
and run it. It installs for your account only and adds Drift to Windows' list of browsers.

Prefer not to install anything? `Drift-<version>-Portable.exe` from the same page runs from
wherever you put it and keeps its settings in a `Drift settings` folder beside itself.

Drift needs Windows 10 or 11 with the Microsoft Edge WebView2 Runtime, which Windows 11 has from
the start.

On a Mac, open `Drift-<version>-Mac.dmg` and drag Drift to Applications. The app runs on Apple
silicon and Intel Macs with macOS 14 or later, and extensions need macOS 15.4. It isn't notarised
by Apple, so the first time, open it from Finder with Control-click, Open, or allow it in System
Settings, Privacy & Security.

## What it does

- **Tabs down the side.** The sidebar holds everything: tabs, the address, back and forward, and
  the window's own buttons in one row at the top, so pages get the full height of the window.
  Drag its edge to resize it, or press `Ctrl+B` to tuck it away until the mouse reaches the
  window's left edge.
- **Nothing jumps.** A tab that opens, closes or is moved slides to its place, and the others make
  room. Menus, the address bar and the tab switcher fade in and out, and all of it is over in a
  fifth of a second.
- **A floating address bar.** `Ctrl+T` or `Ctrl+L` opens it in the middle of the window. It
  searches your open tabs and your history as you type. `Ctrl+J` and `Ctrl+K` walk its list, as
  the arrow keys do.
- **Essentials and pinned tabs.** Drag a tab to the top to pin it, or make it an essential, a tile
  that shows in every workspace. Closing one puts it to sleep instead of losing it. A dragged tab
  comes with the pointer, and the others slide aside to show where it will land. With nothing
  pinned yet, the two places show as a heading and a line each.
- **Workspaces.** Separate sets of tabs for separate things. `Ctrl+Alt+Left` and `Ctrl+Alt+Right`
  move between them.
- **Split view.** Two tabs side by side, with a divider you can drag.
- **Glance.** Hold `Alt` and click a link to open it over the page you're on. Close it, or keep it
  as a tab or beside the page.
- **Extensions.** Open an extension's page on the Chrome Web Store or Edge Add-ons and Drift
  offers to add it. One button in the address box lists them. Password managers and ad blockers
  work, pop-ups and all.
- **A volume for each tab.** The same button has a slider for how loud the page in front plays,
  beside mute. Drift keeps it with the tab.
- **Vim keys, if you want them.** Turn them on in Settings, Shortcuts: `j` and `k` scroll, `f`
  puts a letter on every link, `J` and `K` change tabs, `x` closes one. `i` hands the keys back to
  the page until `Esc`.
- **Ad blocking.** Drift offers uBlock Origin Lite the first time it runs.
- **Easy on memory.** A tab you've left carries on running, but after about half a minute Drift
  starts asking it to use less memory, and keeps asking. After about an hour it's unloaded, and
  loads again when you open it; the settings let you change how long, or say never. A tab that is
  playing sound, downloading or in the middle of loading a page is never unloaded on its own.
  Extensions idling in the background are asked the same, and so is everything else once you've
  turned to another window: the page in front and the engine behind it give back what they aren't
  using until you come back.
- **Idle when you can't see it.** Minimised, on another desktop, wholly behind other windows, or
  with the screen locked or off, Drift stops drawing its pages, as Chrome does. Sound keeps
  playing. A window you can still see keeps drawing, focused or not.
- **Menus that know what you clicked.** Right-click a link to open it in a new tab, in the
  background, beside the page or as a glance. Extensions add their own items.
- **Settings for the engine underneath.** Tracking prevention, site permissions, clearing browsing
  data, the download folder, secure DNS, and whether the keyboard's media keys are Drift's to
  answer. Site names are looked up the way Windows does, so names only your own network knows
  work.
- **Videos wait for you.** A video with sound doesn't start when its tab opens: you press play.
  There's a setting if you'd rather they started.

## Keys

| Keys | Does |
| --- | --- |
| `Ctrl+T` | New tab |
| `Ctrl+L` | Change the address |
| `Ctrl+W` | Close the tab |
| `Ctrl+Shift+T` | Reopen the tab you closed |
| `Ctrl+Tab` | Back to the tab you were on last. Hold `Ctrl` and keep pressing `Tab` for older ones |
| `Ctrl+PgDn`, `Ctrl+PgUp` | Next or previous tab in the list |
| `Ctrl+Shift+PgDn`, `Ctrl+Shift+PgUp` | Move the tab down or up |
| `Ctrl+1` to `Ctrl+9` | Go to a tab by its place |
| `Ctrl+M` | Mute or unmute the tab |
| `Ctrl+Shift+C` | Copy the page's address |
| `Ctrl+B` | Tuck the sidebar away, or bring it back |
| `Ctrl+D` | Pin or unpin the tab |
| `Ctrl+Shift+D` | Make the tab an essential |
| `Ctrl+Alt+V` | Split with the next tab |
| `Ctrl+Alt+U` | Leave split view |
| `Ctrl+Alt+Left`, `Ctrl+Alt+Right` | Previous or next workspace |
| `Alt` + click | Glance at a link |
| `Ctrl+H` | History |
| `Ctrl+J` | Downloads |
| `Ctrl+Shift+A` | Extensions |
| `Ctrl+,` | Settings |
| `Ctrl+Shift+Del` | Clear browsing data |
| `F11` | Full screen |

`Ctrl+Tab` can go down the list instead: Settings, Tabs. The full list is in Settings, Shortcuts.

## What it doesn't do yet

- A tab that was unloaded, or restored after a restart, starts a new back and forward history.
- An extension shows its icon but not the badge or icon changes it makes while running.
- A tab's volume turns down audio and video on the page. Sound a page makes another way, as some
  games do, only mutes.
- With Vim keys on, `/` doesn't open find on the page (`Ctrl+F` does), and a frame from another
  site inside a page only gets the keys that scroll.

## On a Mac

The Mac version is the same browser: the same sidebar, address bar, workspaces, split view,
Glance, essentials and settings, drawn by the same interface. It runs pages with WebKit, the
engine in Safari, and the window has the Mac's own buttons at the top of the sidebar.

- Shortcuts use `Command` where Windows uses `Ctrl`: `⌘T`, `⌘L`, `⌘W`, `⇧⌘T`, `⌘1` to `⌘9`,
  `⌘D`, `⌥⌘V`. A few follow Safari instead: `⌘Y` is history, `⌘[` and `⌘]` go back and forward,
  `⇧⌘[` and `⇧⌘]` change tabs, `⇧⌘M` mutes, `⌃⌘F` is full screen and `⌥⌘I` opens the Web
  Inspector. `Ctrl+Tab` stays `⌃Tab`. Hold `Option` and click a link for a glance. The menu bar
  lists them all.
- Extensions come from the Chrome Web Store as on Windows, and run through WebKit's support for
  Safari's web extensions. uBlock Origin Lite works, with its pop-up and its options page.
  Extensions that need parts of Chrome WebKit doesn't have say so on the Extensions page and
  don't run: among them 1Password and Bitwarden, whose own Mac apps fill passwords in Safari's
  place. Drift doesn't offer those two on a Mac.
- Settings only WebView2 has are left out: tracking prevention levels, secure DNS, saving
  passwords and autofill, media keys, GPU and engine flags. Safari's fraudulent website warning
  takes SmartScreen's place.
- Tabs you've left are unloaded after the time set in Settings, as on Windows, but WebKit has no
  way to ask a page to use less memory before then. Pages you can't see, because the window is
  minimised, covered or on another desktop, are slowed down by WebKit itself.

## Build it yourself

You need [Rust](https://rustup.rs) with the MSVC toolchain.

```
cargo run --release
```

To build the installer and the portable exe into `dist/`, install Inno Setup 6
(`winget install JRSoftware.InnoSetup`) and run:

```
pwsh scripts/package-windows.ps1
```

On a Mac you need Rust and Xcode's command line tools (`xcode-select --install`). `cargo build`
builds only the Windows version, so name the Mac one:

```
cargo run --release -p drift-macos
```

To build `dist/Drift.app` and `dist/Drift-<version>-Mac.dmg`, run:

```
scripts/package-macos.sh
```

It builds for Apple silicon, and for Intel too when that Rust target is installed
(`rustup target add x86_64-apple-darwin`), and joins the two. The app is signed with a Developer
ID certificate if the keychain has one and ad hoc if not. It isn't notarised.

The interface is plain HTML, CSS and JavaScript in `ui/`, built into the exe or the app. While working on it,
set `DRIFT_DEV` to the `ui` folder and Drift reads the files from disk, so a reload shows a change.
`DRIFT_DATA_DIR` gives a copy its own settings and profile, apart from the installed one.

## Licence

GPL-3.0-only. See [LICENSE](LICENSE). The interface is set in Geist, under the SIL Open Font
License (`assets/fonts/Geist-LICENSE.txt`).
