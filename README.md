<img src="assets/icon.svg" width="96" height="96" alt="">

# Drift

A light web browser for Windows, macOS and Linux with its tabs down the side. It runs on a browser
engine your system already has or can install by itself, so the download is a few megabytes. On
Windows and the Mac your Chrome extensions still work. A few things differ [on a Mac](#on-a-mac)
and [on Linux](#what-differs-on-linux).

## Install

Get `Drift-<version>-Setup.exe` from the [latest release](https://github.com/Beroris/drift/releases/latest)
and run it. It installs for your account only and adds Drift to Windows' list of browsers.

Prefer not to install anything? `Drift-<version>-Portable.exe` from the same page runs from
wherever you put it and keeps its settings in a `Drift settings` folder beside itself.

The first time it runs, Drift walks you through setting it up, with a small Drift beside the words
that changes as you choose: the sites you open every day, dark or light, how tabs behave and ad
blocking. It can bring your pinned tabs, open tabs, workspaces, history and search engine over from
Zen or Firefox, or your history from Chrome or Edge, and it lists the extensions you had, to add
again if you want them. Passwords stay where they are. Every step can be skipped, and it's all in
Settings, General later on.

Drift needs Windows 10 or 11 with the Microsoft Edge WebView2 Runtime, which Windows 11 has from
the start.

### On a Mac

Open `Drift-<version>-Mac.dmg` from the [latest release](https://github.com/Beroris/drift/releases/latest)
and drag Drift to Applications. The app runs on Apple silicon and
Intel Macs with macOS 14.2 or later, and extensions need macOS 15.4. It isn't notarised by Apple, so
macOS stops it the first time. Open it once, then go to System Settings, Privacy & Security, and
press Open Anyway beside Drift's name. After 1.12.0 it updates itself from the Applications folder: it
looks once a day and puts a new version in when you quit it. Settings, General changes that.

### On Linux

Get `drift_<version>_amd64.deb` from the [latest release](https://github.com/Beroris/drift/releases/latest),
then, in the folder it's in:

```
sudo apt install ./drift_<version>_amd64.deb
```

On a system without `.deb` packages, unpack `Drift-<version>-linux-x86_64.tar.gz` and copy its `bin`
and `share` folders into `~/.local`.

Drift needs a recent 64-bit Linux, whichever of the two you pick: glibc 2.39 or later, GTK 4.14 or later
and WebKitGTK 6.0 at version 2.52 or later. Ubuntu 26.04 has them all. On an older system `apt` refuses the
`.deb`, and the program from the `.tar.gz` won't start. Videos in some formats also need GStreamer's `libav`
plugins. Drift runs on Wayland and X11.

Settings, tabs and history are in `~/.config/drift` and `~/.local/share/drift`, and what can be made
again is in `~/.cache/drift`.

## What it does

- **Tabs down the side.** The sidebar holds everything: tabs, the address, back and forward, and
  the window's own buttons in one row at the top, so pages get the full height of the window.
  Drag its edge to resize it, or press `Ctrl+B` to tuck it away until the mouse reaches the
  window's left edge. To move the window, drag the top of the sidebar, the top of a page, or
  hold `Alt` and drag anywhere on a page.
- **Nothing jumps.** A tab that opens, closes or is moved slides to its place, and the others make
  room. Menus, the address bar and the tab switcher fade in and out, and all of it is over in a
  fifth of a second.
- **A floating address bar.** `Ctrl+T` or `Ctrl+L` opens it in the middle of the window. It
  searches your open tabs and your history as you type. `git` and `Enter` goes to github.com if you're
  there often, which Settings, Search can turn off. `Ctrl+J` and `Ctrl+K` walk its list, as
  the arrow keys do.
- **Commands in the address bar.** Type `/` for everything Drift can do, and a few more letters to
  narrow it down; the ones you use come first. `/dp` duplicates the tab, `/dp c3` does it three times and `/dp t2` duplicates
  the second tab in the sidebar. The list says what will happen before you press `Enter`, and
  `Tab` finishes what you're typing. Full names work too (`/duplicate tab`), and a slip like `/dpu`
  gets you the one you meant. `/name dp dup` gives a command another name. In Settings, Shortcuts
  you can change every name, and pick the letters that stand for tab, count and workspace.
- **Search any site from the address bar.** `!yt lo-fi` searches YouTube, and so on for more than
  ten thousand sites. Drift looks the bang up itself, so the search goes straight to the site, and
  it suggests bangs as you type one. `@r headphones` looks for Reddit's pages with your own search
  engine. Or type the start of a site's name, press `Tab`, and type what to look for. To add your
  own, search a site and type `/bang` and a word, or go to Settings, Search, where you also pick the
  search engine.
- **Your own shortcuts.** Click a key in Settings, Shortcuts and press another. If something else
  has it, Drift says what, and any key can be put back.
- **Sites keep their keys.** A site with its own use for a key, such as `Ctrl+K` for its search or
  `Ctrl+B` for bold, gets the key and Drift stays out of it. The keys for tabs, windows and the
  address, and any you've set yourself, are always Drift's.
- **Swipe back and forward.** Two fingers sideways on a touchpad go back or forward, with an arrow
  that follows them. A page with a use for the swipe keeps it: a box that scrolls sideways, or a map.
- **Pinch to look closer.** Pinching on a touchpad enlarges the page where the fingers are, as it
  would a picture, and nothing on the page moves about. `Ctrl` with `+`, `-` or the wheel still
  makes the page itself larger, and the address box says by how much. Press that to put it back.
- **Essentials and pinned tabs.** Drag a tab to the top to pin it, or make it an essential, a tile
  that shows in every workspace. Closing one puts it to sleep instead of losing it. A dragged tab
  comes with the pointer, and the others slide aside to show where it will land. With nothing
  pinned yet, the two places show as a heading and a line each.
- **Clear the rest.** "Clear" on the line under the pinned tabs closes every tab below it, except
  the one you're on. `Ctrl+Shift+T` brings them back, one at a time.
- **Pinned tabs know where they belong.** One keeps the address it was pinned at. Wander off, and
  its icon turns into a button under the mouse that takes you back; nothing else does, not sleeping
  and not a restart. Right-click the tab to change the address. Any tab can have a name and an icon
  of your own: double-click its title to rename it.
- **Folders.** Group tabs in folders, pinned or not, and folders in folders. Drag a tab in, out or between
  them. Hold it over a shut folder and the folder opens. A shut folder still shows the tab you're on.
- **Several tabs at once.** `Ctrl` or `Shift` and click selects more than one, to drag, pin, close,
  unload, move, split or copy the addresses of together.
- **Workspaces.** Separate sets of tabs for separate things, each with an icon and a colour if you
  like. Swipe across the sidebar with two fingers to go from one to the next, or press `Alt+1` to
  `Alt+9`. Give a site a workspace and its links open there. One click unloads the tabs of every
  workspace but the one you're in.
- **Separate sign-ins.** A workspace can keep its own, so two accounts on one site are two
  workspaces. Your extensions come along. A workspace that doesn't costs nothing extra.
- **A lock.** Put a workspace behind Windows Hello or a PIN, and it locks when you press
  `Ctrl+Alt+L`, when Windows locks or sleeps, and after a few minutes with nobody there. It keeps
  people out of your tabs. It isn't encryption.
- **Split view.** Up to four pages at once: side by side, stacked or in a grid. Drag a tab onto the
  page and the others slide aside to show where it will land. Drag the dividers to share the room
  out, and drag a page by the line at its top to move it or take it out. `Ctrl+Alt` and a click
  opens a link beside the page.
- **Brain view.** Every tab at once, from every workspace, as previews on a canvas, in groups: by topic, by
  site or by workspace. Drag the canvas to move about it, and zoom with the mouse wheel; on a touchpad, use
  two fingers and a pinch. Click a group's name to zoom to it, or drag the name to put the group somewhere
  else, and it stays there. Drag a card to another group, or onto open ground for a group of its own, and
  Drift remembers where that site goes. Rename a group with the pencil beside its name. Click a card to
  open its tab. Point at one and choose `Use here` to use its page where it is, with the mouse and the
  keyboard, and click the canvas or press `Esc` to leave it. The sound icon beside a tab's name has its volume and mutes it. The tab you point at, the
  one in front and any making a sound run live, and the others are pictured again every few seconds. A tab
  that's unloaded shows the last thing that was in it, greyed out. One you haven't opened yet gets its
  picture by itself: Drift opens its address once, out of sight and muted, and leaves the tab unloaded.
  Those pictures are kept on your computer, and go when the tab is closed or the history is cleared; none
  is kept from a private window or a workspace that locks. Topics are worked out from a tab's address on your computer. Open it with the button at the
  foot of the sidebar or `Ctrl+Shift+B`.
- **Glance.** Hold `Alt` and click a link to open it over the page you're on. It grows out of the link and
  stays with its tab: switch away and it is there when you come back, and the glanced site's
  icon sits on the corner of the tab's own to say it's waiting. Close it, or keep it
  as a tab or beside the page. It works on links in frames, links a site handles itself and
  buttons that go somewhere. In a pinned tab or an essential, a link to another site glances by
  itself, so the tab stays where it is. Settings has the keys, and whether Drift or the site goes
  first when both want the same click.
- **See what's new without opening it.** Rest the mouse on a pinned Gmail, Outlook, GitHub or
  calendar tab and a card beside it lists unread mail, what's waiting for your review, or the day ahead with a
  button to join the next call. Click one to open it over the page you're on. It's off until you
  say yes, for each of them, and Drift asks only the service itself. When something new comes,
  the tab gets a small dot, and Drift or Windows can tell you if you ask them to.
- **Live folders.** Right-click the sidebar for a folder that fills itself: pull requests and
  issues from GitHub, unread mail from Gmail or Outlook, or the latest posts from any site with a feed. What
  has come since you last looked stands out.
- **Small windows for pop-ups.** When a website asks for a window of its own, as a sign-in or a
  popped-out player does, it gets a small one with just the page and its address. `Ctrl+O` makes
  it a tab without loading it again. Hold `Shift` and click a link to open one yourself.
- **Private windows.** `Ctrl+Shift+P` opens one. It's always dark, and once it's closed Drift
  forgets where you went in it and the cookies it was given. Extensions don't run there.
- **Extensions.** Open an extension's page on the Chrome Web Store or Edge Add-ons and Drift
  offers to add it. One button in the address box lists them. Password managers and ad blockers
  work, pop-ups and all, and the pages they open are tabs like any other.
- **Find on a page.** `Ctrl+F` opens a small bar over the page, with the number of matches, and
  choices for whole words and capitals on Windows. `Enter` goes to the next one and `Shift+Enter`
  back.
- **A volume for each tab.** The same button has a slider for how loud the page in front plays,
  beside mute. Drift keeps it with the tab.
- **Pause from the sidebar.** Move the mouse to the sidebar and the picture of each tab that's
  playing turns into a pause button. Over the row there's a skip, where the site offers one, and a
  button that pops its video out into a small window. Tabs that play out of sight wait at the foot
  of the list. `Alt+P` pops out the video on the page in front.
- **One library.** `Ctrl+H` turns the sidebar over to show it: the pages you've been to, your
  downloads, what you've played and the tabs you've closed, in one list by day. Type to search it,
  or type a day. `Enter` opens what you picked, or goes to its tab if it's open already. While a
  file is downloading its button shows how far along it is and opens your downloads. Settings say
  what it opens at otherwise, and can have it open over the page instead.
- **Translates pages, on your PC.** The same button translates the page in front, from 57
  languages, and shows the original again when you ask. It can always translate a language, and
  never translate a site. Nothing on the page is sent anywhere: it uses Mozilla's translator, the
  one in Firefox, and downloads a language (about 15 to 40 MB) the first time you need it.
- **Restyle a site.** Click away the parts you don't want to see, lay a colour over it, or make a
  light site dark and a dark one light. Drift remembers for each site, and you can undo any of it.
  Sites you haven't changed get nothing added.
- **Screenshots.** `Ctrl+Shift+S`, then drag over the page, click a part of it, or take what's
  showing or the whole page, however far down it goes. Copy it or save it. `Enter` does what you
  did last time, so `Ctrl+Shift+S`, `Enter`, `Enter` is a picture taken your usual way.
- **Says what went wrong.** A page that won't open tells you why in plain words, on a screen of
  Drift's own: the site refused, the name doesn't exist, its certificate can't be trusted, the
  page crashed. The engine's code for it, such as `ERR_CONNECTION_REFUSED`, is there too.
- **Vim keys, if you want them.** Turn them on in Settings, Shortcuts: `j` and `k` scroll, `f`
  puts a letter on every link, `J` and `K` change tabs, `x` closes one. `i` hands the keys back to
  the page until `Esc`. Each one has a switch of its own, and can be another key, or two.
- **Ad blocking.** Drift offers uBlock Origin Lite the first time it runs, and has it hide cookie
  banners too. Settings, Privacy turns that off.
- **Keeps itself current.** Once a day, while you're using it, Drift looks for a new version. It
  fetches it quietly, checks it's the one that was published, and puts it in when you close Drift.
  Settings can have it ask first, or not look. The portable exe replaces itself and keeps its name.
- **Easy on memory.** A tab you've left carries on running, but after about half a minute Drift
  starts asking it to use less memory, and keeps asking. After about an hour it's unloaded, and
  loads again when you open it; the settings let you change how long, or say never. A tab that is
  playing sound, downloading or in the middle of loading a page is never unloaded on its own.
  Nor is one that's sending something, or that you typed in or gave a file to. If you like, tabs
  can sleep first: Settings, Tabs has it, off to begin with. Drift watches a tab for two minutes,
  leaves it awake if it's at work, and says why in its right-click menu. Keep this site awake,
  there too, spares a site for good.
  Extensions idling in the background are asked the same, and so is everything else once you've
  turned to another window: the page in front and the engine behind it give back what they aren't
  using until you come back.
- **Instant back and forward.** Drift can keep a tab's last pages ready, so going back shows them
  at once. It takes more memory, and is off until you turn it on in Settings, Engine.
- **Idle when you can't see it.** Minimised, on another desktop, wholly behind other windows, or
  with the screen locked or off, Drift stops drawing its pages, as Chrome does. Sound keeps
  playing. A window you can still see keeps drawing, focused or not.
- **Menus that know what you clicked.** Right-click a link to open it in a new tab, in the
  background, beside the page or as a glance. Extensions add their own items.
- **Settings for the engine underneath.** Tracking prevention, site permissions, clearing browsing
  data, the download folder, secure DNS, and whether the keyboard's media keys are Drift's to
  answer. Site names are looked up the way Windows does, so names only your own network knows
  work.
- **Find a setting.** Type in the box at the top of the settings, or press `Ctrl+F` there, and
  the settings that match show together from every section.
- **The same settings on each PC, if you run a server.** Give Drift the address of your own sync server
  and a token in Settings, General, and most settings follow you from one PC to the next. Changes made
  while the server is away are kept and sent later. Tabs, pins and history don't travel. It's off,
  and contacts nothing, until you fill those in.
- **Secure connections only, if you want it.** Drift asks every site for its secure version, and
  warns you before opening one that has none. Your own network is left alone.
- **Scam warnings, if you want them.** They're off on Windows and on a Mac until you turn them on in
  Settings, Privacy, so Drift doesn't warn you about known scam sites or harmful downloads. They're
  off because checking means telling another company where you go. On Windows the switch is Microsoft
  Defender SmartScreen: while it's on, Microsoft is sent the addresses of sites you visit and details
  of files you download. While it's off, none of that is sent for checking. On a Mac it's called
  Fraudulent website warning, and [works differently](#on-a-mac-1). On Linux there's no such check.
- **A clean slate each time, if you want it.** Drift can clear history, cookies and more whenever
  it closes, and leave the sites you list signed in.
- **Videos wait for you.** A video with sound doesn't start when its tab opens: you press play.
  There's a setting if you'd rather they started.
- **AI tools can use it, if you let them.** Coding assistants on your PC can open tabs of their
  own in the Drift you already have open, read pages, take pictures of them (even with Drift
  minimised or behind other windows), try CSS, change the page size or colour scheme, click and
  type. See [AI tools](#ai-tools) below. Off until you turn it on.

## AI tools

Drift has a small built-in [MCP](https://modelcontextprotocol.io) server, so an AI tool can work
in your browser instead of a separate one.

- **Turn it on** in Settings, AI tools. Off, nothing listens. The first time a tool connects,
  Drift asks you on a small card, and remembers your yes.
- **A tool gets tabs of its own.** They sit in a group under the tool's name, below your tabs,
  open behind the tab you're on, and close when the tool goes. One you're looking at when it goes
  becomes yours. **Its tabs are signed in as you are**, like your other tabs, so on sites you're
  signed in to it sees what you see. Stop, beside its name, cuts it off and closes them.
- **It can ask for one of yours.** It says why, and Drift shows a card where you pick the tab, or
  don't. It never learns which tabs you have, and a no reads the same whatever the reason. A
  shared tab has a small mark; press it to take the tab back. Sharing also ends when the tab goes
  to another site, its workspace locks, or the tool goes, and what the tool changed on the page
  comes off.
- **What it can't do.** Read cookies, saved passwords, history or settings; type in password
  fields; go to `file:`, `javascript:` or Drift's own pages; answer a page's
  dialogs; or use a private window. Everything a page says is handed over marked as the page's words,
  not instructions.
- **It can download files, if you let it.** That's off at first. Turn it on in Settings, AI tools, and
  list the sites it may download from. A tool can't change the list. It presses a button or link in one
  of its own tabs, or in one you shared with it, and Drift fetches that one file, up to 1 GB, into "AI
  downloads" in your download folder.
  - Nothing else downloads from a tab a tool has used, even if you press it yourself, since Drift can't tell
    its files from yours there. That goes for a tab you shared too, once the tool has done more than read
    it, and for tabs its page opened or was opened by. A card says which file was held back, and
    one press on it downloads the file for you. A new address you type in that tab is yours again.
  - On Windows that isn't watertight once the page has closed. Drift keeps such pages for five minutes, with
    nothing in them, to stop files that come late. It keeps the 30 newest at most, and closes them sooner
    if you delete their workspace or close Drift. A file that comes after that can land in your download
    folder. Drift doesn't open it.
  - If a site keeps its files at another address, Drift shows you which and you allow it or don't.
  - Nothing is fetched from your home network or your computer, or over a connection that can't be trusted.
    On Windows, one rare case can get past that: a device at home with a public IPv6 address of its own, if a site you
    listed points its name at it just after Drift has looked the name up, and the device holds a trusted
    certificate for that name.
  - A slow file is given up on when hardly any of it comes for a minute and a half.
  - A file never replaces another, and Drift never opens one by itself. Your downloads list says which
    tool fetched it, and pressing a program there shows it in its folder instead of starting it.
  - Shortcut files are refused, and so are sites that turn automated tools away.
- **It can work in a page's frames, on Windows.** It reads and uses what's in them, one in another
  too, as long as they're from the same site as the page and can be seen. Of a frame from another
  site it's only told that there is one.
- **It never clicks in another site's frame,** even when one is hidden inside something of the page's
  own. Those clicks are left to you.
- **It rests when it isn't used.** A tool's tab that's been left alone for half a minute is put to
  sleep, and wakes as it was when the tool next uses it. A tool that keeps a tab open still costs
  the memory that page holds, like any tab.

To add Drift to a tool, run one of these once in Command Prompt, with the path to your Drift.exe
if it isn't the installed one. Settings, AI tools shows the exact line for the copy you're running.

```
claude mcp add --scope user drift -- "%LOCALAPPDATA%\Programs\Drift\Drift.exe" mcp
codex mcp add drift -- "%LOCALAPPDATA%\Programs\Drift\Drift.exe" mcp
```

Any other tool that takes a local MCP server can run `Drift.exe mcp`. Drift has to be open for it
to work.

## What differs on Linux

The interface is the same page, and nearly everything above works the same way. These differ:

- **No extensions.** WebKitGTK can't run Chrome extensions, so Drift doesn't offer any. That goes for
  uBlock Origin Lite too.
- **1Password is built in.** Drift fills user names, passwords and one-time codes from the 1Password
  app. See [1Password on Linux](#1password-on-linux). Other password managers have to be used from
  their own apps.
- **Ad blocking is built in.** Drift blocks ads and trackers with the EasyList, EasyPrivacy and
  uBlock Origin lists, and closes pop-ups that lead to ad sites. It hides cookie banners with uBlock
  Origin's lists for them. Settings, Privacy has a switch for each, and the button in the address box
  lets one site off both. Drift doesn't touch the ads inside YouTube videos, and some sites notice it
  that uBlock Origin itself would get past. The first start after a change to the lists takes about
  half a minute to get the banner rules ready.
- **No scam warnings.** WebKitGTK has no check for known scam sites, so there's no switch for one.
- **The lock takes a PIN only.** It locks when the screen does.
- **No popping a video out** into a window of its own, and no saved passwords or form details.
- **Tabs are unloaded, but don't sleep first.** WebKitGTK gives Drift no way to pause a page, or to ask
  one to use less memory. It slows the timers of pages you can't see by itself.
- **WebKit does the swiping and pinching** on a touchpad or touch screen, so they look and feel as they
  do in other WebKit browsers.
- **Media keys** act on the page that's playing through the desktop's own media controls.
- **News comes as your desktop's own notifications.** If they're turned off there, Settings, Live says
  so.
- **The token for settings sync is in your desktop's keyring**, GNOME Keyring or KWallet for example. If
  there's no keyring, or it stays locked, Drift says so and doesn't sync. It never writes the token in a
  file.
- **Many desktops use `Alt` and a drag to move windows** and take `Alt` and a click with it. If a glance
  doesn't open, pick another key in Settings, Split view and Glance.
- **Updates** go in as Drift closes if you unpacked it into your home folder. The `.deb` belongs to the
  system, so Drift fetches the new one and waits for you to press Restart, and the system asks for
  your password.
- Drift follows the desktop's dark or light setting, and asks for files and folders with the
  desktop's own dialogs.

### AI tools on Linux

They work as described [above](#ai-tools), through a socket that only Drift's own program can use, under
your own account, and only while AI tools are on. To add Drift to a tool, run one of these once in a
terminal. Settings, AI tools has the exact line for the copy you're running.

```
claude mcp add --scope user drift -- /usr/bin/drift mcp
codex mcp add drift -- /usr/bin/drift mcp
```

The socket is in the folder your desktop keeps for running programs, `$XDG_RUNTIME_DIR`. Without that
folder, or if somebody else could get into it, no tool can connect, and Settings says why.

- A tool's clicks and typing are done by a script. A page can tell them from yours, some pages ignore
  them, and nothing shows as hovered. The tool is told so.
- A tool can't show a page in another colour scheme, click or type in a frame from another site, choose
  files, or open a list, a calendar or a colour picker. It fills those in instead.
- A tool's tabs don't go to sleep between uses. They stay open until the tool or you close them.
- Pictures show dots over password fields, also over ones the page itself is showing.
- Drift doesn't fill in anything from 1Password in a tab a tool has. Take the tab back first.

### 1Password on Linux

1. Install the 1Password app from 1Password's own `.deb` or `.rpm`, not the Snap or Flatpak, and sign
   in to it.
2. In the app, open Settings, Developer, and turn on "Integrate with other apps".
3. In Drift, open Settings, Privacy, type your account's name as it's shown at the top of the app's
   sidebar, and press Connect. 1Password asks you to approve Drift.

Click in a sign-in box and press the key that shows beside it, or press `Ctrl+Shift+X`. If you have
several sign-ins for the site, Drift asks which. 1Password asks you to approve Drift again after it has
been locked, or after ten minutes of not being used.

Drift only offers a sign-in on the website it was saved for, and doesn't put one saved for `https` in a
page that isn't. It asks 1Password for a password when it's about to fill it and keeps no copy. It
doesn't save new sign-ins to 1Password, use passkeys, or fill a sign-in form that a page shows inside a
frame from another site, or one in a mini window.

## Keys

| Keys | Does |
| --- | --- |
| `Ctrl+T` | New tab |
| `Ctrl+L` | Change the address |
| `Ctrl+W` | Close the tab |
| `Ctrl+Shift+T` | Reopen the tab you closed |
| `Ctrl+Shift+P` | New private window |
| `Ctrl+Tab` | Back to the tab you were on last. Hold `Ctrl` and keep pressing `Tab` for older ones |
| `Ctrl+PgDn`, `Ctrl+PgUp` | Next or previous tab in the list |
| `Ctrl+Shift+PgDn`, `Ctrl+Shift+PgUp` | Move the tab down or up |
| `Ctrl+1` to `Ctrl+9` | Go to a tab by its place |
| `Ctrl+M` | Mute or unmute the tab |
| `Ctrl+Shift+C` | Copy the page's address |
| `Ctrl+Alt+Shift+C` | Copy it as a Markdown link |
| `Ctrl` or `Shift` + click a tab | Select several tabs. The keys that copy, pin and close then act on them all |
| `Ctrl+Shift+S` | Take a screenshot |
| `Ctrl+Shift+X` | Fill the sign-in form from 1Password, on Linux |
| `Ctrl+B` | Tuck the sidebar away, or bring it back |
| `Ctrl+Shift+B` | Open or close the brain view |
| `Ctrl+D` | Pin or unpin the tab |
| `Ctrl+Shift+D` | Make the tab an essential |
| `Ctrl+Alt+V`, `Ctrl+Alt+H`, `Ctrl+Alt+G` | Split side by side, stacked or in a grid |
| `Ctrl+Alt+U` | Leave split view |
| `Ctrl+Alt+Left`, `Ctrl+Alt+Right` | Previous or next workspace |
| `Alt+1` to `Alt+9` | Go to a workspace by its place |
| `Ctrl+Alt+L` | Lock the workspaces that lock |
| `Alt` + click | Glance at a link. On a tab in the sidebar, open it beside the page |
| `Ctrl+Alt` + click | Open a link beside the page |
| `Ctrl+Alt+K` | Glance at the link under the mouse, or the one the keyboard is on |
| `Ctrl+Alt+O` | Keep the glance as a tab |
| `Shift+Enter` in the address bar | Open it as a glance |
| `Shift` + click | Open a link in a small window |
| `Ctrl+O` | Make a small window's page a tab |
| `Ctrl+H`, `Alt+Shift+L` | Library |
| `Ctrl+J` | Library, at your downloads |
| `Alt+P` | Pop the page's video out, or put it back |
| `Ctrl+Shift+A` | Extensions |
| `Ctrl+,` | Settings |
| `Ctrl+Shift+Del` | Clear browsing data |
| `F11` | Full screen |

`Ctrl+Tab` can go down the list instead: Settings, Tabs. The full list is in
Settings, Shortcuts, where you can change them.

## What it doesn't do yet

- Folders of pinned tabs brought over from Zen are laid out flat.
- A tab that was unloaded, or restored after a restart, starts a new back and forward history.
- An extension shows its icon but not the badge or icon changes it makes while running.
- A tab's volume doesn't turn down text a page has the system read aloud. On Linux, a frame inside
  the page follows the slider only once it loads again.
- An extension in a workspace with its own sign-ins is set up and signed in apart from the same
  one elsewhere.
- A site's skip buttons can be missing the first time it plays, until it moves to its next track.
  Drift remembers the site after that.
- A download that was cut off when Drift closed starts again from the beginning.
- Clearing when Drift closes leaves the sites you list signed in only where workspaces share their
  sign-ins. A workspace with its own is cleared whole.
- Translating leaves out frames from other sites, text in pictures, and what's typed in boxes. A
  colour laid over a site isn't in its screenshots.
- A whole-page screenshot stops after 30,000 pixels of page, for pages that never end.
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
- A shortcut you've changed means the same key on every device that syncs. `Ctrl` there is `⌘` here,
  and `Alt` is `⌃⌥`. If macOS or Drift already uses that key on a Mac, it's `⌃⌥⌘` with the same
  letter. Settings, Shortcuts shows the keys as a Mac has them.
- The token for settings sync is in your keychain. After you put in a new version, macOS may ask
  whether Drift can use it.
- Extensions come from the Chrome Web Store as on Windows, and run through WebKit's support for
  Safari's web extensions. uBlock Origin Lite works, with its pop-up and its options page, and
  so do Bitwarden and 1Password. Drift puts a small stand-in in front of each extension's
  background for the parts of Chrome WebKit lacks, such as `chrome.notifications`. There's no
  native messaging, so 1Password can't talk to its desktop app, and an extension that needs
  more of Chrome than that says so on the Extensions page and doesn't run.
- Cookie banners are hidden with uBlock Origin Lite's list, as on Windows. WebKit takes about ten
  seconds to put the list in after you add the extension or change the setting.
- AI tools work as described [above](#ai-tools), through a socket that only your user account can
  open and only while AI tools are on. To add Drift to a tool, run one of these once in Terminal:

  ```
  claude mcp add --scope user drift -- /Applications/Drift.app/Contents/MacOS/drift mcp
  codex mcp add drift -- /Applications/Drift.app/Contents/MacOS/drift mcp
  ```

  A tool can't click a list, a date or a colour field, or type in a field that offers suggestions,
  because macOS would open its menu on your screen. It fills them in instead, and it can't choose
  files. It hears a shared tab's console only from when you shared it.
- A file an AI tool downloads is fetched by Drift itself, with that tab's sign-ins, so a site that wants
  to see a browser may refuse it. If the Mac reaches the internet through a proxy, tools can't download.
  macOS checks the file before it's first opened, like any other from the internet.
- Tabs left alone go to sleep and wake when you come back, as on Windows, using WebKit's own page
  suspension. Instant back and forward follows the setting, as on Windows.
- Notifications from live folders and news are Mac notifications, and only the installed app
  can show them.
- Settings only WebView2 has are left out: tracking prevention levels, secure DNS, saving
  passwords and autofill, media keys, GPU and engine flags. In SmartScreen's
  place there's the warning Safari has for fraudulent websites. It's off too until you turn it on in
  Settings, Privacy. While it's on, macOS may send a short code worked out from an address, but not
  the address itself, to Google, or to Tencent if your Mac is set
  to China or Hong Kong. Dragging a page to move the window isn't there yet either: use the top
  of the sidebar.
- Tabs you've left are unloaded after the time set in Settings, as on Windows, but WebKit has no
  way to ask a page to use less memory before then. Pages you can't see, because the window is
  minimised, covered or on another desktop, are slowed down by WebKit itself.
- Outlook isn't offered as a live folder source, because WebKit can't see the sign-in it needs.

## Build it yourself

### For Windows

You need [Rust](https://rustup.rs) with the MSVC toolchain.

```
cargo run --release
```

To build the installer and the portable exe into `dist/`, install Inno Setup 6
(`winget install JRSoftware.InnoSetup`) and run:

```
pwsh scripts/package-windows.ps1
```

Copies of Drift learn of a new version from one small file, `update.json`, at the address in
`platforms/windows/src/update.rs`. After a release is up, `pwsh scripts/write-update.ps1` writes
it, and it goes up last. `scripts/update-key.ps1` makes a key to sign it with. If the Linux files from
`scripts/package-linux.sh`, or the disk image from `scripts/package-macos.sh`, are in `dist/` too, the
same file tells copies on Linux and on Macs about them.

### For Linux

You need [Rust](https://rustup.rs) and the headers for GTK and WebKitGTK. On Ubuntu:

```
sudo apt install build-essential pkg-config libgtk-4-dev libwebkitgtk-6.0-dev
cargo run --release -p drift-linux
```

`scripts/package-linux.sh` builds the `.deb` and the `.tar.gz` into `dist/`. They run on systems with a
C library at least as new as the one they were built on.

### For macOS

You need Rust and Xcode's command line tools (`xcode-select --install`). `cargo build`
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
ID certificate if the keychain has one, otherwise with the maker's own certificate if that's on the Mac,
and ad hoc if neither is. It isn't notarised.

How a release is made for all three is in [RELEASING.md](RELEASING.md).

### Working on it

The interface is plain HTML, CSS and JavaScript in `ui/`, built into the exe or the app. While working on it,
set `DRIFT_DEV` to the `ui` folder and Drift reads the files from disk, so a reload shows a change.
`DRIFT_DATA_DIR` gives a copy its own settings and profile, apart from the installed one. With that
set, `DRIFT_UPDATE_FROM` is another address to look for updates at, and `DRIFT_IMPORT_FROM` a folder
with `Roaming` and `Local` in it to look for other browsers in. On Linux that folder stands in for
the home folder.

Everything with a key or a command is listed in `ui/shared/actions.js`; its first lines say how to
add one. `node scripts/sync-bangs.mjs` fetches the latest list of bangs.

## Licence

GPL-3.0-only. See [LICENSE](LICENSE). The interface is set in Geist, under the SIL Open Font
License (`assets/fonts/Geist-LICENSE.txt`). Translation uses Mozilla's Bergamot translator
(`ui/chrome/bergamot.js`, from [mozilla/translations](https://github.com/mozilla/translations)),
under the [Mozilla Public License 2.0](https://www.mozilla.org/MPL/2.0/). The site marks in the welcome are from
[Simple Icons](https://simpleicons.org), under CC0. The list of bangs is made from Kagi's and Unduck's, both under the
MIT License (`ui/shared/bangs-LICENSE.txt`). The Linux version carries ad lists by others, under the
licences in [their folder](platforms/linux/lists/README.md).
