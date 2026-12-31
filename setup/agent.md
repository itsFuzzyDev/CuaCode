# Let your agent do it

[Start here](../setup.md) | [Mac](mac.md) | [Linux](linux.md) | [Windows](windows.md) | **Agent prompt**

If you have an agent that can run commands on this computer, give it this prompt. Change the values under **My setup details** first. Do not put an API key there.

```text
Install CuaCode for me. First read My setup details. Use each value where its name in square brackets appears later.

My setup details:
- folder: ~/CuaCode
- provider: ollama
- model: ask me
- other info: none

Instructions:
Clone https://github.com/itsFuzzyDev/CuaCode.git into [folder]. If a checkout is already there, use it and keep any changes in it. Read setup.md and the page for this system in setup/, and follow them. Your goal is:
- the installer finished, and `cuacode --list` prints the commands, or on Windows `cuacode doctor` prints the version;
- Clovi is built;
- ~/.cuacode/config.json names [provider] and [model].

Check first that Python 3.10 or newer and Rust are installed. Ask me before you install anything system-wide, such as Rust, Xcode command line tools, Visual Studio Build Tools or a package that needs sudo. Use [other info] as extra context. Ignore it when it says none.

If ~/.cuacode/config.json exists, change only the provider and the model in it, and keep everything else. If it does not exist, write it in the form setup.md shows. Do not ask me for an API key and do not print one. Tell me the environment variable or the setting where I put it myself.

Do not start `cuacode` with no arguments, `cuacode clovi` or another screen. They need a real terminal with a person at it. Do not change macOS privacy settings, the permission mode or my shell's startup files. If ~/.local/bin is not on my PATH, give me the line to add.

Do not say that it works until the checks above pass. Then tell me what you installed, what is left for me to do, and the command that starts it.
```

After that, start `cuacode` yourself, put in your key with `/provider`, and send a message. On a Mac, [allow it to use your apps](mac.md#3-let-it-use-your-apps) if you want that.
