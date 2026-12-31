# Install on a Mac

[Start here](../setup.md) | **Mac** | [Linux](linux.md) | [Windows](windows.md) | [Agent prompt](agent.md)

You need Python 3.10 or newer, Rust, and Apple's command line tools. Using apps needs macOS 14 or later. Talking to a chat needs macOS 26 or later.

## 1. Install

```sh
xcode-select --install
git clone https://github.com/itsFuzzyDev/CuaCode.git
cd CuaCode
./install.sh
```

The script does these things and uses again what is already there:

| Step | Where it goes |
| --- | --- |
| Makes a Python environment and installs the packages | `venv/` in the checkout |
| Builds the screens and the Mac helper | `rust/target/release/` and `native/mac/.build/` |
| Writes the `cuacode` command | `~/.local/bin/cuacode` |

`./install.sh --no-build` sets up Python only. `./install.sh --no-venv` installs into the Python it finds.

## 2. Start it and choose a model

```sh
cuacode
```

Then [choose a model](../setup.md#choose-a-model).

## 3. Let it use your apps

Skip this if you only want files and the shell. Using apps stays off until macOS allows it for the terminal you run CuaCode in.

1. In Clovi, open `/settings` and choose "Computer use".
2. Press enter on the first row. It opens the page in System Settings for the first permission that is missing.
3. Allow your terminal there. Come back and do the same for the next one.
4. Open your terminal again after you allow the second one.

| Permission | What it is for |
| --- | --- |
| Accessibility | clicking, typing and reading what is in a window |
| Screen & System Audio Recording | pictures of a window |

The agent asks before it uses an app, unless your permission mode says otherwise. The same list has the apps you allowed for longer than one chat, and the apps it may never use.

## 4. Talk to it

On macOS 26 or later, type `/voice`. macOS asks for the microphone and Accessibility. Then hold the right option key, talk and let go. "Dictation" in `/settings` has the key, the microphone and the rest.

Speech never allows a tool. You always allow one with a key.

<details>
<summary>Build one screen, or run without installing</summary>

```sh
./build.sh clovi     # build one screen
./run.sh             # build what is out of date and start Clovi
```

</details>
