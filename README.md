# Rebar

**A fast status bar for macOS, with menus that do things.** Join a Wi-Fi network, connect your headphones, change the volume or see what keeps the processor busy, all from the bar. Written in Rust without a single dependency, it runs no scripts and uses about 0.2% of one processor core.

![Switching workspaces, joining Wi-Fi, connecting a speaker, changing the volume, the calendar and the themes](docs/demo.webp)

## Install

```sh
brew tap matthewgson/tap
brew trust matthewgson/tap                          # if your Homebrew has this command
brew install matthewgson/tap/rebar
brew install --cask font-jetbrains-mono-nerd-font   # the icons are in it
brew services start rebar                           # now, and at every login
```

Rebar takes the place of Apple's menu bar and hides it when it starts. It still slides down when you push the pointer against the top of the screen. `hide_menu_bar = false` in the settings leaves it alone.

Rebar asks for a permission only when you choose *Allow Rebar…* in a menu:

| Permission | Without it |
|---|---|
| Location | Wi-Fi works, but macOS hides the names of networks |
| Bluetooth | no device list |
| Accessibility; on macOS 27 it is called System & App Protection Override (in the clock's menu) | the bar covers the top of notifications |

It sends nothing anywhere. To remove it: `brew services stop rebar && brew uninstall rebar`. Apple's menu bar stays hidden until you choose otherwise: System Settings > Menu Bar (Control Center before macOS 26) > *Automatically hide and show the menu bar*.

This is a first release, tested only on macOS 26. It needs Apple silicon and should run on macOS 14 or later; please report what you find.

## Speed

Measured side by side on an M2 Max. SketchyBar 2.24.1 ran twice: with [a setup that shows about what Rebar shows](bench/sketchybarrc), and with the small example it comes with.

| | Rebar | SketchyBar, same items | SketchyBar, its example |
|---|---:|---:|---:|
| Processor, share of one core, scripts included | **0.18%** | 5.98% | 0.22% |
| Memory, without the scripts | **14.5 MB** | 20.8 MB | 25.9 MB |
| A change of workspace starts to show after | **17 ms** | 61 ms | |

SketchyBar itself is light, as its example shows. What costs time is live numbers: each needs a script, started again and again. Rebar starts none. macOS tells it when something changes, and only processor, memory and network are read on a timer, every two seconds.

A change of workspace runs one script per workspace in SketchyBar, which then switches at once. Rebar hears about it directly and glides to the new one, which takes another 0.13 seconds.

`bench/run.sh` repeats the measurement on your Mac in a little over a minute.

## What it shows

| Item | Click |
|---|---|
| Apple | About, Settings, Activity Monitor, Lock Screen, Sleep, Restart, Shut Down, the theme |
| Workspaces | go there ([Tilescape](https://github.com/matthewgson/tilescape) or [AeroSpace](https://github.com/nikitabobko/AeroSpace)) |
| Dropbox, Google Drive, OneDrive | open the folder, or start the app |
| Processor, memory | graph or breakdown, and the apps that use the most |
| Network | graph, addresses, VPN |
| Keyboard | choose the input source |
| Bluetooth | on or off, connect and disconnect, battery levels, pair new devices |
| Sound | volume, mute, output and input devices. Scroll over the item for volume, right-click to mute |
| Wi-Fi | on or off, join known and new networks, signal, channel, speed, security |
| VPN, battery | details |
| Clock | calendar |

With a menu open, move along the bar to open the others. Arrows or `j` `k` move, Return chooses, `h` `l` change the volume or the month, Esc closes.

With several displays, each has its own bar with its own workspaces: bright on the display that has the keyboard, quieter on the others.

The right side looks the same on every display and fits beside the camera of a 16-inch MacBook Pro. Names are cut short so that they never make it wider; the menus have more room for them. On a smaller display, islands that do not fit there sit to the left of the camera. Over a full-screen app, the bar disappears. That includes games, video players and presentations that fill the display without macOS's own full screen: they hide the menu bar, and Rebar goes with it. A window that is only as large as the display leaves the bar where it is.

macOS shows notifications where the bar is. If you allow it, Rebar keeps them just below; `banners = false` in the settings turns that off.

## Settings

`~/.config/rebar/rebar.toml` needs only what differs from [the built-in settings](config/rebar.toml): the theme, colors, font, clock format, whether to move notifications and to hide Apple's menu bar, and which items go where. Then `rebar reload`. If there is a mistake in it, `rebar check-config` says where; until that is fixed, Rebar starts with the built-in settings.

```sh
rebar theme            # list the themes
rebar theme kanagawa   # change to one
rebar menu wifi        # open a menu, for a hot key
rebar status           # what the bar knows, for finding problems
rebar help
```

The font has to be a [Nerd Font](https://www.nerdfonts.com). If the one in the settings is missing, Rebar tries a few other common ones.

## From source

```sh
scripts/bundle.sh --install    # ~/Applications/Rebar.app, and `rebar` in ~/.local/bin
scripts/switch.sh rebar        # the same, then stop SketchyBar and start Rebar, now and at every login
scripts/switch.sh sketchybar   # and back; SketchyBar's settings are never touched
```

It needs Rust and the Xcode command line tools, nothing else. macOS ties permissions to an app's signature, so with an ad hoc one they have to be given again after each build. A self-signed certificate named "Rebar Code Signing" avoids that.

## License

[MIT](LICENSE)
