"""What macOS lets the terminal do, as one JSON object: {"control": true, "screen": false}.

A program of its own because macOS tells a program about the screen once, and it goes on hearing
that however the person changes it. macOS goes by the terminal all of this runs in, so the answer
is the one the helper beside this would get, and the helper does not have to be built for it.

With `control` or `screen` after it, macOS asks the person for that one too. That is also what
puts the terminal in the list in System Settings.
"""
import ctypes
import json
import sys
import time

lib = ctypes.CDLL("/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices")
for name in ("AXIsProcessTrusted", "AXIsProcessTrustedWithOptions", "CGPreflightScreenCaptureAccess", "CGRequestScreenCaptureAccess"):
    getattr(lib, name).restype = ctypes.c_bool


def ask_control():
    core = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
    make = core.CFDictionaryCreate
    make.restype = ctypes.c_void_p
    make.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_long, ctypes.c_void_p, ctypes.c_void_p]
    key = ctypes.c_void_p.in_dll(lib, "kAXTrustedCheckOptionPrompt")
    yes = ctypes.c_void_p.in_dll(core, "kCFBooleanTrue")
    kinds = [ctypes.addressof(ctypes.c_char.in_dll(core, n)) for n in ("kCFTypeDictionaryKeyCallBacks", "kCFTypeDictionaryValueCallBacks")]
    lib.AXIsProcessTrustedWithOptions.argtypes = [ctypes.c_void_p]
    lib.AXIsProcessTrustedWithOptions(make(None, ctypes.byref(key), ctypes.byref(yes), 1, *kinds))


asked = sys.argv[1:]
if "control" in asked: ask_control()
if "screen" in asked: lib.CGRequestScreenCaptureAccess()
# The question is put up by another program, which does not do it for one that is gone.
if asked: time.sleep(0.5)
print(json.dumps({"control": lib.AXIsProcessTrusted(), "screen": lib.CGPreflightScreenCaptureAccess()}))
