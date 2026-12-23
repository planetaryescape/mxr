#!/usr/bin/env python3
import os
import plistlib
import struct
import sys
import unicodedata

MAC_EPOCH_DELTA = 2082844800


def mac_timestamp(unix_ts):
    val = int(unix_ts) + MAC_EPOCH_DELTA
    return max(0, min(val, 0xFFFFFFFF))


def build_alias_v2(mount_point, rel_path):
    mount_point = unicodedata.normalize("NFC", mount_point)
    full_path = os.path.join(mount_point, rel_path)
    parent_path = os.path.dirname(full_path)
    vol_name = os.path.basename(mount_point.rstrip("/"))
    parent_name = os.path.basename(parent_path)
    target_name = os.path.basename(full_path)

    vol_st = os.stat(mount_point)
    parent_st = os.stat(parent_path)
    target_st = os.stat(full_path)

    vol_cr = mac_timestamp(getattr(vol_st, "st_birthtime", vol_st.st_mtime))
    target_cr = mac_timestamp(getattr(target_st, "st_birthtime", target_st.st_mtime))

    vol_name_bytes = vol_name.encode("mac_roman", errors="replace")[:27]
    target_name_bytes = target_name.encode("mac_roman", errors="replace")[:63]

    extras = bytearray()

    def add_extra(tag, data):
        extras.extend(struct.pack(">hH", tag, len(data)))
        extras.extend(data)
        if len(data) & 1:
            extras.append(0)

    add_extra(0, parent_name.encode("utf-8"))
    add_extra(1, struct.pack(">I", parent_st.st_ino & 0xFFFFFFFF))
    carbon_path = f"{vol_name}:{rel_path.replace('/', ':')}"
    add_extra(2, carbon_path.encode("utf-8"))
    u_target = target_name.encode("utf-16-be")
    add_extra(14, struct.pack(">H", len(u_target) // 2) + u_target)
    u_vol = vol_name.encode("utf-16-be")
    add_extra(15, struct.pack(">H", len(u_vol) // 2) + u_vol)
    add_extra(18, ("/" + rel_path.lstrip("/")).encode("utf-8"))
    add_extra(19, mount_point.encode("utf-8"))
    extras.extend(struct.pack(">hH", -1, 0))

    total_len = 150 + len(extras)
    header = struct.pack(
        ">4sHHHB27sI2sHIB63sII4s4shhIH10s",
        b"\x00\x00\x00\x00",
        total_len,
        2,
        0,
        len(vol_name_bytes),
        vol_name_bytes.ljust(27, b"\x00"),
        vol_cr,
        b"H+",
        5,
        parent_st.st_ino & 0xFFFFFFFF,
        len(target_name_bytes),
        target_name_bytes.ljust(63, b"\x00"),
        target_st.st_ino & 0xFFFFFFFF,
        target_cr,
        b"\x00\x00\x00\x00",
        b"\x00\x00\x00\x00",
        -1,
        -1,
        0x00000D02,
        0,
        b"\x00" * 10,
    )
    return header + bytes(extras)


def encode_record(filename, code, dtype, payload):
    name_u16 = filename.encode("utf-16-be")
    out = bytearray()
    out.extend(struct.pack(">I", len(name_u16) // 2))
    out.extend(name_u16)
    out.extend(code)
    out.extend(dtype)
    if dtype == b"blob":
        out.extend(struct.pack(">I", len(payload)))
        out.extend(payload)
    elif dtype == b"long":
        out.extend(struct.pack(">I", payload))
    elif dtype == b"type":
        out.extend(payload)
    else:
        raise ValueError(f"Unsupported dtype: {dtype!r}")
    return bytes(out)


def build_ds_store(records):
    records = sorted(records, key=lambda r: (r[0].lower(), r[1]))

    leaf = bytearray(struct.pack(">II", 0, len(records)))
    for rec in records:
        leaf.extend(encode_record(*rec))
    if len(leaf) > 4096:
        raise ValueError("DS_Store leaf exceeded 4096 bytes")
    leaf.extend(b"\x00" * (4096 - len(leaf)))

    dsdb = struct.pack(">IIIII", 2, 0, len(records), 1, 4096)
    dsdb = dsdb.ljust(32, b"\x00")

    root_addr = 0x2000 | 11
    dsdb_addr = 0x20 | 5
    leaf_addr = 0x1000 | 12

    root = bytearray()
    root.extend(struct.pack(">II", 3, 0))
    offsets = [root_addr, dsdb_addr, leaf_addr] + [0] * (256 - 3)
    for off in offsets:
        root.extend(struct.pack(">I", off))
    root.extend(struct.pack(">I", 1))
    root.append(4)
    root.extend(b"DSDB")
    root.extend(struct.pack(">I", 1))

    free_lists = {i: [] for i in range(32)}
    free_lists[6] = [0x40]
    free_lists[7] = [0x80]
    free_lists[8] = [0x100]
    free_lists[9] = [0x200]
    free_lists[10] = [0x400]
    free_lists[11] = [0x800, 0x2800]
    free_lists[12] = [0x3000]
    for i in range(32):
        items = free_lists[i]
        root.extend(struct.pack(">I", len(items)))
        for off in items:
            root.extend(struct.pack(">I", off))
    if len(root) > 2048:
        raise ValueError("DS_Store root exceeded 2048 bytes")
    root.extend(b"\x00" * (2048 - len(root)))

    body = bytearray(0x4000)
    body[0x00:0x20] = struct.pack(">4sIII16s", b"Bud1", 0x2000, 2048, 0x2000, b"\x00" * 16)
    body[0x20:0x40] = dsdb
    body[0x1000:0x2000] = leaf
    body[0x2000:0x2800] = root

    return struct.pack(">I", 1) + bytes(body)


def main():
    if len(sys.argv) < 2:
        sys.stderr.write("Usage: write-ds-store.py <mount-point>\n")
        sys.exit(2)

    mount_point = sys.argv[1]
    alias_bytes = build_alias_v2(mount_point, ".background/background.tiff")

    bwsp = plistlib.dumps(
        {
            "ContainerShowSidebar": False,
            "ShowPathbar": False,
            "ShowSidebar": False,
            "ShowStatusBar": False,
            "ShowTabView": False,
            "ShowToolbar": False,
            "WindowBounds": "{{200, 140}, {660, 400}}",
        },
        fmt=plistlib.FMT_BINARY,
    )

    icvp = plistlib.dumps(
        {
            "arrangeBy": "none",
            "backgroundColorBlue": 0.955,
            "backgroundColorGreen": 0.931,
            "backgroundColorRed": 0.918,
            "backgroundImageAlias": alias_bytes,
            "backgroundType": 2,
            "gridOffsetX": 0.0,
            "gridOffsetY": 0.0,
            "gridSpacing": 100.0,
            "iconSize": 112.0,
            "labelOnBottom": True,
            "showIconPreview": True,
            "showItemInfo": False,
            "textSize": 13.0,
            "viewOptionsVersion": 1,
        },
        fmt=plistlib.FMT_BINARY,
    )

    records = [
        (".", b"bwsp", b"blob", bwsp),
        (".", b"icvp", b"blob", icvp),
        (".", b"vSrn", b"long", 1),
        (".", b"vstl", b"type", b"icnv"),
        ("Email To-Dos.app", b"Iloc", b"blob", struct.pack(">II8s", 178, 196, b"\xff\xff\xff\xff\xff\xff\x00\x00")),
        ("Applications", b"Iloc", b"blob", struct.pack(">II8s", 482, 196, b"\xff\xff\xff\xff\xff\xff\x00\x00")),
    ]

    ds_path = os.path.join(mount_point, ".DS_Store")
    with open(ds_path, "wb") as f:
        f.write(build_ds_store(records))


if __name__ == "__main__":
    main()
