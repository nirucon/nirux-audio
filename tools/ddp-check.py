#!/usr/bin/env python3
"""An independent DDP 2.00 audio CD checker.

Written apart from the Rust reader in crates/nirumasterlab-core/src/ddp.rs
(it shares no code and was written from the field table only), so a fileset
that both read the same way is not just agreeing with itself.

    ddp-check.py DIR          print the disc as JSON
    ddp-check.py DIR --quiet  only check (exit 1 on any error)

It checks: DDPID level and type, every DDPMS packet, that each named stream
exists with the length DDPMS gives, the PQ descriptor (entry layout, BCD-free
decimal times, increasing positions, lead-in and lead-out), the CD-Text packs
(CRC-16 of every pack, sequence numbers, size packs) and CHECKSUM.MD5.
"""

import hashlib
import json
import os
import sys

SECTOR = 2352
errors = []


def err(msg):
    errors.append(msg)


def field(rec, off, width):
    return rec[off:off + width].decode("latin-1").rstrip(" ")


def find(dirpath, name):
    for f in os.listdir(dirpath):
        if f.upper() == name.upper():
            return os.path.join(dirpath, f)
    return None


def crc16(data):
    crc = 0
    for b in data:
        crc ^= b << 8
        for _ in range(8):
            crc = ((crc << 1) ^ 0x1021) if crc & 0x8000 else crc << 1
            crc &= 0xFFFF
    return crc ^ 0xFFFF


def read_cdtext(raw):
    if len(raw) % 18:
        err("CD-Text is not a whole number of 18 byte packs")
        return {}
    kinds = {0x80: "title", 0x81: "performer", 0x82: "songwriter",
             0x83: "composer", 0x84: "arranger", 0x85: "message"}
    text = {}
    size_packs = 0
    for k in range(len(raw) // 18):
        p = raw[k * 18:(k + 1) * 18]
        if crc16(p[:16]) != (p[16] << 8 | p[17]):
            err(f"CD-Text pack {k}: CRC mismatch")
        if p[2] != k % 256:
            err(f"CD-Text pack {k}: sequence number {p[2]}")
        if p[0] == 0x8F:
            size_packs += 1
        if p[0] in kinds:
            text.setdefault(p[0], []).append(p)
    if raw and size_packs != 3:
        err(f"CD-Text has {size_packs} size packs, not 3")
    out = {}
    for kind, packs in text.items():
        first = packs[0][1] & 0x7F
        data = b"".join(p[4:16] for p in packs)
        strings = data.split(b"\0")
        prev = ""
        for i, s in enumerate(strings):
            n = first + i
            if s == b"\t":
                v = prev
            else:
                v = s.decode("latin-1")
            prev = v
            if v:
                out.setdefault(str(n), {})[kinds[kind]] = v
    return out


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return 2
    d = sys.argv[1]
    quiet = "--quiet" in sys.argv
    idp = find(d, "DDPID")
    if not idp:
        print("no DDPID", file=sys.stderr)
        return 1
    ddpid = open(idp, "rb").read()
    if len(ddpid) != 128:
        err(f"DDPID is {len(ddpid)} bytes, not 128")
    if field(ddpid, 0, 8) != "DDP 2.00":
        err(f"DDPID level {field(ddpid, 0, 8)!r}")
    if field(ddpid, 87, 2) != "CD":
        err(f"DDPID type {field(ddpid, 87, 2)!r}")
    upc = field(ddpid, 8, 13)
    if upc and not (upc.isdigit() and len(upc) == 13):
        err(f"DDPID UPC/EAN {upc!r}")
    ms = open(find(d, "DDPMS"), "rb").read()
    if len(ms) % 128:
        err("DDPMS is not a whole number of 128 byte packets")
    streams = []
    for k in range(len(ms) // 128):
        r = ms[k * 128:(k + 1) * 128]
        if field(r, 0, 4) != "VVVM":
            err(f"DDPMS packet {k} does not start with VVVM")
            continue
        s = {
            "type": field(r, 4, 2),
            "length": int(field(r, 14, 8) or "0"),
            "start": field(r, 22, 8),
            "sub": field(r, 30, 8),
            "mode": field(r, 38, 4),
            "pregap": field(r, 46, 4),
            "name_len": field(r, 71, 3),
            "file": field(r, 74, 17),
        }
        path = find(d, s["file"]) if s["file"] else None
        if not path:
            err(f"DDPMS packet {k}: file {s['file']!r} missing")
        else:
            size = os.path.getsize(path)
            want = s["length"] * SECTOR if s["type"] == "D0" else s["length"]
            if size != want:
                err(f"{s['file']}: {size} bytes, DDPMS says {want}")
        if s["name_len"] != "017":
            err(f"DDPMS packet {k}: name length {s['name_len']!r}")
        streams.append(s)
    main_s = [s for s in streams if s["type"] == "D0"]
    pq_s = [s for s in streams if s["sub"] == "PQ DESCR"]
    if len(main_s) != 1 or main_s[0]["mode"] != "DA70":
        err("expected one D0 stream with mode DA70")
    if len(pq_s) != 1:
        err("expected one PQ DESCR stream")
        print("\n".join(errors), file=sys.stderr)
        return 1
    total = main_s[0]["length"] if main_s else 0
    pq = open(find(d, pq_s[0]["file"]), "rb").read()
    if len(pq) % 64:
        err("PQ descriptor is not a whole number of 64 byte entries")
    entries = []
    last = -1
    for k in range(len(pq) // 64):
        e = pq[k * 64:(k + 1) * 64]
        if field(e, 0, 4) != "VVVS":
            err(f"PQ entry {k} does not start with VVVS")
            continue
        m, s, f = (int(field(e, o, 2)) for o in (10, 12, 14))
        if s > 59 or f > 74:
            err(f"PQ entry {k}: bad time {m}:{s}:{f}")
        pos = (m * 60 + s) * 75 + f
        if pos < last:
            err(f"PQ entry {k}: time goes back")
        last = pos
        entries.append({
            "track": field(e, 4, 2), "index": int(field(e, 6, 2)), "sector": pos,
            "control": int(field(e, 16, 2), 16) >> 4, "isrc": field(e, 20, 12),
            "upc": field(e, 32, 13),
        })
    if not entries or entries[0]["track"] != "00":
        err("PQ does not start with the lead-in entry (track 00)")
    if not entries or entries[-1]["track"] != "AA":
        err("PQ does not end with the lead-out (track AA)")
    elif entries[-1]["sector"] != total:
        err(f"lead-out at {entries[-1]['sector']}, image has {total} sectors")
    tracks = {}
    for e in entries:
        if e["track"] in ("00", "AA"):
            if e["upc"] != upc:
                err(f"PQ {e['track']} UPC/EAN {e['upc']!r} differs from DDPID")
            continue
        t = tracks.setdefault(int(e["track"]), {"indexes": {}, "isrc": e["isrc"]})
        t["indexes"][e["index"]] = e["sector"]
        t["control"] = e["control"]
        if e["isrc"] != t["isrc"]:
            err(f"track {e['track']}: ISRC differs between its entries")
        if e["isrc"] and not (len(e["isrc"]) == 12 and e["isrc"][:2].isalpha()
                             and e["isrc"][2:5].isalnum() and e["isrc"][5:].isdigit()):
            err(f"track {e['track']}: ISRC {e['isrc']!r} is not valid")
    nums = sorted(tracks)
    if nums != list(range(1, len(nums) + 1)):
        err(f"track numbers {nums}")
    for n in nums:
        if 1 not in tracks[n]["indexes"]:
            err(f"track {n} has no index 01")
    if 1 in tracks and tracks[1]["indexes"].get(1) != 150:
        err("track 1 index 01 is not at 00:02:00")
    cdtext = {}
    tx = [s for s in streams if s["sub"] == "CDTEXT"]
    if tx:
        cdtext = read_cdtext(open(find(d, tx[0]["file"]), "rb").read())
    md5 = find(d, "CHECKSUM.MD5")
    checked = 0
    if md5:
        for line in open(md5, encoding="latin-1"):
            line = line.strip()
            if not line:
                continue
            h, name = line.split(None, 1)
            name = name.lstrip("*")
            p = find(d, name)
            if not p:
                err(f"CHECKSUM.MD5 names a missing file {name}")
                continue
            if hashlib.md5(open(p, "rb").read()).hexdigest() != h.lower():
                err(f"MD5 mismatch: {name}")
            checked += 1
    else:
        err("no CHECKSUM.MD5")
    out = {
        "upc_ean": upc, "total_sectors": total, "md5_files": checked,
        "tracks": [
            {"number": n, "isrc": tracks[n]["isrc"], "control": tracks[n]["control"],
             "indexes": {str(k): v for k, v in sorted(tracks[n]["indexes"].items())}}
            for n in nums
        ],
        "cdtext": cdtext,
        "errors": errors,
    }
    if not quiet:
        print(json.dumps(out, indent=1, sort_keys=True, ensure_ascii=False))
    for e in errors:
        print("ERROR: " + e, file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
