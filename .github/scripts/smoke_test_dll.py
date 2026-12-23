#!/usr/bin/env python3
"""Load a 32-bit Glide DLL away from its preferred base and call into it.

Needs a 32-bit Python on Windows. Checks that every name in the .def file is
exported, then opens a Glide window. Without a Vulkan driver the open may fail,
but it must return instead of crashing.

Usage: smoke_test_dll.py <dll> <def>
"""

import ctypes
import os
import re
import struct
import sys

MEM_RESERVE = 0x2000
PAGE_NOACCESS = 0x01
GR_RESOLUTION_640X480 = 7


def def_names(path):
    """Names listed under EXPORTS, including the plain names behind aliases."""
    names, exports = set(), False
    with open(path, encoding="utf-8") as file:
        for line in file:
            line = line.split(";")[0].strip()
            if exports and line:
                names.update(re.split(r"\s*=\s*", line))
            exports |= line == "EXPORTS"
    return sorted(names)


def main(dll_path, def_path):
    if ctypes.sizeof(ctypes.c_void_p) != 4:
        sys.exit("needs a 32-bit Python")
    os.environ["GLIDEVK_WINDOWED"] = "1"

    with open(dll_path, "rb") as file:
        header = file.read(4096)
    pe = struct.unpack_from("<I", header, 0x3C)[0]
    base = struct.unpack_from("<I", header, pe + 24 + 28)[0]

    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.VirtualAlloc.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_uint32, ctypes.c_uint32]
    kernel32.VirtualAlloc.restype = ctypes.c_void_p
    kernel32.GetProcAddress.argtypes = [ctypes.c_void_p, ctypes.c_char_p]
    kernel32.GetProcAddress.restype = ctypes.c_void_p
    # Fails if something already occupies the base, which serves as well.
    kernel32.VirtualAlloc(base, 0x10000, MEM_RESERVE, PAGE_NOACCESS)

    dll = ctypes.WinDLL(os.path.abspath(dll_path))
    print(f"{dll_path}: preferred base {base:#x}, loaded at {dll._handle:#x}", flush=True)
    if dll._handle == base:
        sys.exit("the DLL was not relocated")

    names = def_names(def_path)
    missing = [name for name in names if not kernel32.GetProcAddress(dll._handle, name.encode())]
    if not names or missing:
        sys.exit(f"missing exports ({len(missing)} of {len(names)}): {missing}")
    print(f"  {len(names)} exports present", flush=True)

    dll.grGlideInit()
    result = dll.grSstWinOpen(0, GR_RESOLUTION_640X480, 0, 0, 0, 2, 1)
    print(f"  grSstWinOpen returned {result}", flush=True)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(*sys.argv[1:])
