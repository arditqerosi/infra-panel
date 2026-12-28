#!/usr/bin/env python3
"""Makes countries.gz from DB-IP's free country list, which is new every month.

    python3 src-tauri/src/server/country/update.py            this month's
    python3 src-tauri/src/server/country/update.py 2026-12    another month's

Licence: CC BY 4.0. The screen that shows the countries must link to https://db-ip.com.
"""

import csv
import datetime
import gzip
import io
import ipaddress
import pathlib
import struct
import subprocess
import sys

month = sys.argv[1] if len(sys.argv) > 1 else datetime.date.today().strftime("%Y-%m")
url = f"https://download.db-ip.com/free/dbip-country-lite-{month}.csv.gz"
# curl, since a Python built without OpenSSL cannot open https.
answer = subprocess.run(["curl", "-sSfL", "--max-time", "120", url], check=True, stdout=subprocess.PIPE).stdout
rows = csv.reader(io.StringIO(gzip.decompress(answer).decode()))
ranges = [(ipaddress.ip_address(first), ipaddress.ip_address(last), country) for first, last, country in rows]


def starts(version, shift):
    """Where each country begins. The list has no gaps, so the end is the next start."""
    found, expected = [], 0
    for first, last, country in ranges:
        if first.version != version:
            continue
        if int(first) != expected or len(country) != 2 or not country.isascii():
            sys.exit(f"{url}: not the expected shape at {first}")
        expected = int(last) + 1
        start = int(first) >> shift
        if found and found[-1][0] == start:
            found.pop()
        if not found or found[-1][1] != country:
            found.append((start, country))
    if len(found) < 100_000:
        sys.exit(f"{url}: only {len(found)} ranges of IPv{version}")
    return found


def pack(found, number):
    return struct.pack(">I", len(found)) + b"".join(struct.pack(number, start) for start, _ in found) + "".join(c for _, c in found).encode()


# Of an IPv6 address the first half says whose network it is.
packed = pack(starts(4, 0), ">I") + pack(starts(6, 64), ">Q")
target = pathlib.Path(__file__).with_name("countries.gz")
target.write_bytes(gzip.compress(packed, 9, mtime=0))
print(f"{target}: {target.stat().st_size} bytes, from {url}")
