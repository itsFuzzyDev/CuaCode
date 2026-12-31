import sys, platform
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent))

OS = platform.system()

def _platform_module():
    if OS == "Darwin": import _list_macos as m
    elif OS == "Windows": import _list_windows as m
    else: import _list_linux as m
    return m

def run(args: dict, ctx) -> dict:
    m = _platform_module()
    out = {"running": m.running(), "installed": m.installed()}
    if OS != "Darwin": return out
    from handler import apps
    blocked = sorted(apps.blocked().values(), key=str.lower)
    if not blocked: return out
    # Said apart, or a blocked app looks like one that is not installed.
    no = {name.lower() for name in blocked}
    return {**{k: [a for a in names if a.lower() not in no] for k, names in out.items()}, "blocked": blocked}
