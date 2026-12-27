import os, re, subprocess

def running() -> list[str]:
    """The apps with something to see. From a tool that needs no permission: System Events has the
    same list, and without a permission of its own it said that nothing was running."""
    ask = lambda *a: subprocess.run(["lsappinfo", *a], capture_output=True, text=True, timeout=5, check=True).stdout
    apps = []
    for asn in re.findall(r"ASN:0x[0-9a-f]+-0x[0-9a-f]+", ask("visibleProcessList")):
        # Its name in the list itself can have other signs for the spaces.
        name = re.search(r'"([^"\n]+)"', ask("info", "-only", "name", asn))
        # WhatsApp has a mark in its name that is not seen, and with it no other tool finds the app.
        if name: apps.append(re.sub(r"[\u200e\u200f\u202a-\u202e]", "", name[1]))
    return apps

def installed() -> list[str]:
    apps = []
    for d in ("/Applications", "/System/Applications", os.path.expanduser("~/Applications")):
        try:
            for f in os.listdir(d):
                if f.endswith(".app"): apps.append(f[:-4])
        except Exception:
            pass
    return sorted(set(apps))
