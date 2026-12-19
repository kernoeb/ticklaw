<h1 align="center">Ticklaw</h1>

<p align="center">
  <a href="https://github.com/kernoeb/ticklaw/actions/workflows/ci.yml"><img src="https://github.com/kernoeb/ticklaw/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <img src="https://img.shields.io/badge/licence-MIT-111111?style=flat-square&labelColor=555555" alt="Licence: MIT">
  <img src="https://img.shields.io/badge/rust-1.99-111111?style=flat-square&labelColor=555555" alt="Rust 1.99">
  <img src="https://img.shields.io/badge/Wear%20OS-Android%209-111111?style=flat-square&labelColor=555555" alt="Wear OS on Android 9">
  <img src="https://img.shields.io/badge/watch%20app-21%20KB-111111?style=flat-square&labelColor=555555" alt="Watch app: 21 KB">
  <img src="https://img.shields.io/badge/RAM-~7%20MB%20each-111111?style=flat-square&labelColor=555555" alt="RAM: about 7 MB on the watch and on the Mac">
</p>

Ticklaw shows what Claude Code is doing on an old Wear OS watch, and taps your wrist when it needs you.

The name is a **tick**, a **claw**, and a **tickle** on the wrist.

<p align="center"><img src="docs/screenshot.png" alt="Four watch screens. Needs you: an amber mascot waves above four session dots. Working: a green mascot types, with the project name and the battery. Done: it has happy eyes. Sleeping: it is grey with its eyes closed." width="900"></p>

- The mascot shows the state of Claude Code: thinking, working, waiting for you, done or stopped by an error.
- The watch taps once when Claude has finished, and twice when it needs your answer or stopped on an API error.
- It stays silent while you use the Mac. It only taps when nobody has touched the keyboard or the mouse for a minute.
- With several sessions, the one that needs you comes first. Each session has a dot, up to 6. A ring is a finished session.
- When the Mac goes to sleep, the watch turns its Bluetooth off to save battery. It turns it back on when you wake its screen.
- Tap the screen to go through the sessions and see the battery. It says "AFK" when the Mac is out of reach. Press and hold to open the settings.
- Your prompts and your code never leave the Mac. Nothing goes through the internet.
- The watch app is a full home screen in plain Java, with no library. The mascot only moves while the screen is on and something is happening.

| Claude Code | The mascot | Taps |
|---|---|---|
| nothing is running | grey, asleep | |
| thinking | looks up | |
| using a tool | types | |
| needs your answer | amber, waves | 2 |
| has finished | happy eyes, jumps for a moment | 1 |
| stopped by an API error | red, crossed eyes | 2 |

## How it works

```
Claude Code -> hooks -> ticklaw (Rust, on the Mac) -> Bluetooth Low Energy -> watch (Java)
```

1. Claude Code runs a hook at each event. The hook keeps the event type, the session and the folder name, and drops the rest.
2. `ticklaw` works out one state for each session.
3. It sends the sessions to the watch over an encrypted Bluetooth connection: state, minutes and the first 16 bytes of the folder name. Quiet changes wait up to 12 seconds, so the watch can sleep. A tap goes out at once.

## What you need

- a Mac with [Rust](https://rustup.rs)
- a watch with Wear OS on Android 9, with developer options and ADB debugging turned on
- a JDK and the Android SDK, with build tools 36.0.0 and platform 33

I have only tested it on a Fossil Q Explorist Gen 3 from 2017.

## Install

1. Build the watch app, install it and make it the home screen:

   ```sh
   watch/build.sh
   adb install -r watch/build/ticklaw.apk
   adb shell cmd package set-home-activity --user 0 dev.ticklaw.watch/.Home
   ```

2. On the watch, turn off the always-on screen in the display settings. With it on, Wear OS puts its own home screen back.
3. Build the Mac program and start it with your session:

   ```sh
   mac/install.sh
   ```

4. Allow Bluetooth on the Mac, then accept the pairing on both screens.
5. Add the hooks to Claude Code:

   ```sh
   ~/Applications/ticklaw.app/Contents/MacOS/ticklaw install
   ```

   Your other hooks stay as they are, and the old settings are kept in `~/.claude/settings.json.ticklaw-backup`.

The log is in `~/Library/Logs/ticklaw.log`.

To find how far the watch reaches, run `~/Applications/ticklaw.app/Contents/MacOS/ticklaw signal` and walk around. For 3 minutes, the watch shows the signal in dBm and 4 bars, and taps once when the link is close to dropping.

## Use it in your own scripts

```sh
alias ticklaw=~/Applications/ticklaw.app/Contents/MacOS/ticklaw
make build; ticklaw send done my-project
ticklaw send sleeping
```

The states are `sleeping`, `thinking`, `working`, `waiting`, `done` and `failed`.

## Uninstall

```sh
~/Applications/ticklaw.app/Contents/MacOS/ticklaw uninstall
launchctl bootout gui/$(id -u)/dev.ticklaw.mac
rm ~/Library/LaunchAgents/dev.ticklaw.mac.plist
rm -r ~/Applications/ticklaw.app
adb uninstall dev.ticklaw.watch
```

## Credits

- [Notchi](https://github.com/sk-ruban/notchi) gave me the idea. It does this in the notch of a MacBook. Ticklaw shares no code with it.
- The mascot copies the shape of the Claude Code mascot, which belongs to Anthropic. This project is not made or approved by Anthropic.

## Licence

The code is under the [MIT licence](LICENSE). The licence does not cover the mascot.
