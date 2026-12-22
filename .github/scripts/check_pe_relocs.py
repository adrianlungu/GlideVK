#!/usr/bin/env python3
"""Fail if an i686 PE DLL has base relocations that do not point into its image.

Some MinGW linkers emit base relocations for section-relative (SECREL32) TLS
offsets. When the DLL is loaded away from its preferred base, the loader then
adds the load delta to those offsets and the first thread-local access crashes.
A valid HIGHLOW relocation always patches an address inside the image.

Usage: check_pe_relocs.py <dll>...
"""

import struct
import sys

IMAGE_FILE_MACHINE_I386 = 0x14C
PE32_MAGIC = 0x10B
BASERELOC_DIRECTORY = 5
IMAGE_REL_BASED_HIGHLOW = 3


def u16(data, offset):
    return struct.unpack_from("<H", data, offset)[0]


def u32(data, offset):
    return struct.unpack_from("<I", data, offset)[0]


def check(path):
    """Return (number of HIGHLOW relocations, [(address, patched value)] of bad ones)."""
    with open(path, "rb") as file:
        data = file.read()
    pe = u32(data, 0x3C)
    if data[:2] != b"MZ" or data[pe : pe + 4] != b"PE\0\0":
        raise ValueError("not a PE file")
    optional = pe + 24
    if u16(data, pe + 4) != IMAGE_FILE_MACHINE_I386 or u16(data, optional) != PE32_MAGIC:
        raise ValueError("not an i386 PE32 file")

    base = u32(data, optional + 28)
    size = u32(data, optional + 56)
    table = optional + u16(data, pe + 20)
    sections = [
        struct.unpack_from("<IIII", data, table + 40 * i + 8) for i in range(u16(data, pe + 6))
    ]

    def file_offset(rva):
        for _, address, raw_size, raw_offset in sections:
            if address <= rva < address + raw_size:
                return rva - address + raw_offset
        raise ValueError(f"RVA {rva:#x} is not backed by the file")

    rva, length = struct.unpack_from("<II", data, optional + 96 + 8 * BASERELOC_DIRECTORY)
    if not rva or not length:
        raise ValueError("no base relocations")

    total, bad = 0, []
    block = file_offset(rva)
    end = block + length
    while block < end:
        page, block_size = struct.unpack_from("<II", data, block)
        if block_size < 8:
            break
        for entry in range(block + 8, block + block_size, 2):
            value = u16(data, entry)
            if value >> 12 != IMAGE_REL_BASED_HIGHLOW:
                continue
            total += 1
            target = page + (value & 0xFFF)
            patched = u32(data, file_offset(target))
            if not base <= patched < base + size:
                bad.append((base + target, patched))
        block += block_size
    if not total:
        raise ValueError("no HIGHLOW relocations")
    return total, bad


def main(paths):
    if not paths:
        print(__doc__, file=sys.stderr)
        return 2
    failed = False
    for path in paths:
        try:
            total, bad = check(path)
        except (OSError, ValueError, struct.error) as error:
            print(f"{path}: {error}", file=sys.stderr)
            failed = True
            continue
        print(f"{path}: {total} relocations, {len(bad)} invalid")
        for address, patched in bad:
            print(f"  {address:#x} patches {patched:#x}", file=sys.stderr)
        failed |= bool(bad)
    return int(failed)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
