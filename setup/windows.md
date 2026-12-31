# Install on Windows

[Start here](../setup.md) | [Mac](mac.md) | [Linux](linux.md) | **Windows** | [Agent prompt](agent.md)

CuaCode runs on Windows 10 and 11 without WSL. You need:

- Python 3.10 or newer, with `venv`
- Rust with the MSVC toolchain
- Visual Studio Build Tools with **Desktop development with C++**

## 1. Install

In PowerShell:

```powershell
git clone https://github.com/itsFuzzyDev/CuaCode.git
cd CuaCode
powershell -ExecutionPolicy Bypass -File .\install.ps1
```

The script does these things and uses again what is already there:

| Step | Where it goes |
| --- | --- |
| Makes a Python environment and installs the packages | `.venv\` in the checkout |
| Builds the screens | `rust\target\release\` |
| Puts the `cuacode` command on your `PATH` | this checkout's `bin\` |

It keeps going when one screen does not build. `--no-build` sets up Python only, and `--no-venv` installs into the Python it finds.

## 2. Start it and choose a model

Open a new terminal, so that it has the new `PATH`:

```powershell
cuacode
```

Then [choose a model](../setup.md#choose-a-model). The settings are in `%USERPROFILE%\.cuacode\config.json`.

## 3. Let it use your apps

Windows needs no permission for this. The agent moves your real pointer and types into the window in front, so leave the mouse and keyboard alone while it works in an app.

- It puts your terminal on the left 30% of the screen and the app on the right 70%.
- It cannot type into a program that runs as administrator, unless CuaCode does too.
- It cannot see or answer a UAC prompt.

## Update

Close CuaCode first, because Windows cannot replace a program that is open:

```powershell
cuacode doctor --upgrade
```

If you used `quik` or `fastrs` before, the first upgrade may stop with an error about `cuacode-quik`. Run `cuacode` once more. It builds Clovi, removes the old screens and starts.

## Keys that differ

- `Ctrl+J` makes a new line. Many Windows terminals send Shift+Enter as plain Enter.
- Characters behind AltGr, such as `@` on a German keyboard, are typed as text and open no menu.

<details>
<summary>Install by hand</summary>

From the checkout:

```powershell
py -3 -m venv .venv
.\.venv\Scripts\python.exe -m pip install -r requirements.txt
cd rust
cargo build --release -p cuacode-clovi --bin clovi
cargo build --release -p cuacode-rs --bin cuacode-doctor
cd ..
$env:PATH = "$PWD\bin;$env:PATH"
```

Build one program for each cargo call. The window app is not built on Windows.

</details>

<details>
<summary>Start a screen without the cuacode command</summary>

Say which worker and which Python to use:

```powershell
$env:CUACODE_PYTHON = "$PWD\.venv\Scripts\python.exe"
$env:CUACODE_WORKER = "$PWD\main.py"
.\rust\target\release\clovi.exe
```

A new chat works in the folder you started it from. `CUACODE_CWD` sets another one.

</details>

[rust/NOTES.md](../rust/NOTES.md#the-windows-console) explains how CuaCode handles the Windows console.
