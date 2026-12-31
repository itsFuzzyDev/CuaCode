# Install on Linux

[Start here](../setup.md) | [Mac](mac.md) | **Linux** | [Windows](windows.md) | [Agent prompt](agent.md)

You need Python 3.10 or newer with `venv`, and Rust. On Debian and Ubuntu, `venv` is the package `python3-venv`.

## 1. Install

```sh
git clone https://github.com/itsFuzzyDev/CuaCode.git
cd CuaCode
./install.sh
```

The script does these things and uses again what is already there:

| Step | Where it goes |
| --- | --- |
| Makes a Python environment and installs the packages | `venv/` in the checkout |
| Builds the screens | `rust/target/release/` |
| Writes the `cuacode` command | `~/.local/bin/cuacode` |

It keeps going when one screen does not build. `./install.sh --no-build` sets up Python only.

## 2. Start it and choose a model

```sh
cuacode
```

Then [choose a model](../setup.md#choose-a-model).

## 3. Let it use your apps

Skip this if you only want files and the shell. The agent clicks, types and finds windows with `xdotool`, so install that with your package manager.

- `xdotool` is an X11 tool. On Wayland it only reaches apps that run through XWayland.
- On Wayland, pictures of the screen come from the desktop's screenshot portal.
- The agent moves your real pointer. Leave the mouse and keyboard alone while it works in an app.

## 4. Keep the scheduler running

Skip this if you have no [scheduled agents](../SCHEDULES.md). This writes a systemd unit for your user, starts it, and starts it again when you log in:

```sh
cuacode schedule install-service
```

## Use it on a machine without a screen

Install CuaCode there and run `cuacode` over ssh. Files, commands and the web need no desktop.

You can also keep the screen on your own computer and run only the worker there. Add the machine to `~/.cuacode/hosts.json` on your computer:

```json
[{"name": "server", "ssh": "me@server.example.com", "dir": "/home/me/CuaCode", "python": "/home/me/CuaCode/venv/bin/python3"}]
```

`ssh` is anything the `ssh` command accepts, and `dir` is the CuaCode checkout on that machine. A chat there goes on when you disconnect. It needs `tmux` on that machine, and it runs with permissions off, because there may be nobody to ask.
