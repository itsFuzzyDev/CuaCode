# Set up CuaCode

[**Start here**](setup.md) | [Mac](setup/mac.md) | [Linux](setup/linux.md) | [Windows](setup/windows.md) | [Agent prompt](setup/agent.md)

Setup has two steps. Install CuaCode with the page for your system, then choose a model.

| System | Chat, files and shell | Using apps | Talking to it | Guide |
| --- | --- | --- | --- | --- |
| Mac | Yes | In the background, macOS 14 or later | macOS 26 or later | [Install on a Mac](setup/mac.md) |
| Linux | Yes | With your pointer, through `xdotool` | No | [Install on Linux](setup/linux.md) |
| Windows 10 or 11 | Yes | With your pointer | No | [Install on Windows](setup/windows.md) |

> [!TIP]
> Want an agent to do the work? Copy the [agent prompt](setup/agent.md).

## Before you start

- You need Python 3.10 or newer.
- You need Rust from [rustup.rs](https://rustup.rs/) to build the screens. There are no prebuilt binaries, and without Rust you get only the worker.
- You need an account with a model provider, or a server of your own that speaks the OpenAI API.
- The first build takes minutes and a few gigabytes of disk.

## Choose a model

Start a chat with `cuacode` and type `/provider`. Pick a provider, give it a key if it asks for one, and pick a model.

You can do the same by hand. The first launch writes `~/.cuacode/config.json`:

```json
{
  "active": "ollama",
  "providers": {
    "ollama":    {"model": "", "api_key": "", "params": {}},
    "anthropic": {"model": "", "api_key": "", "params": {}}
  }
}
```

Set `active` to the provider you want and fill in its `model`. The key can be in the file or in an environment variable:

| Provider | Environment variable |
| --- | --- |
| `ollama` | `OLLAMA_API_KEY`, or run `ollama signin` |
| `anthropic` | `ANTHROPIC_API_KEY` |
| `openai` | `OPENAI_API_KEY` |
| `openrouter` | `OPENROUTER_API_KEY` |
| `nvidia` | `NVIDIA_API_KEY` |
| `deepseek` | `DEEPSEEK_API_KEY` |
| `together` | `TOGETHER_API_KEY` |
| `qubrain` | `QB_API_KEY` |

CuaCode reads the file again for every message, so a change works at once.

## Check that it works

```sh
cuacode doctor
```

It prints the version, the checkout, the worker, and whether there is an update. Then start `cuacode` and send a message.

## Update

In Clovi, `/settings` shows the version and updates it. From a shell on any system:

```sh
cuacode doctor --upgrade
```

Both only move forward along `main`. If your copy has commits of its own, they refuse and change nothing.

`quik` and `fastrs` are gone, and Clovi replaced both. After an update, `cuacode quik` starts Clovi with the same chats.

## If a step fails

- **`cuacode` is not found.** The installer put it in `~/.local/bin`, which is not on your `PATH`. Add it, or set `CUACODE_BIN` to a folder that is and run `./install.sh` again.
- **No Python was found.** Set `CUACODE_PYTHON` to the interpreter you want and run the installer again.
- **The dependencies do not load.** Delete the `venv` folder in the checkout and run the installer again.
- **Cargo is not installed.** Install Rust, then run `./build.sh`.
- **It runs another copy's worker.** `CUACODE_WORKER` is set in your shell. Run `unset CUACODE_WORKER`.
