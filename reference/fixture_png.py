# SPDX-License-Identifier: GPL-2.0-or-later
"""Generate RGB8 and decode RGB8/RGBA8 PNGs for synthetic parity fixtures."""

import struct
import zlib


def rgba_or_rgb_pixels(png):
    if png[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("Missing PNG signature")
    i=8
    compressed=[]
    size=None
    while i+12<=len(png):
        n=struct.unpack_from(">I",png,i)[0]
        typ=png[i+4:i+8]
        payload=png[i+8:i+8+n]
        crc=struct.unpack_from(">I",png,i+8+n)[0]
        if zlib.crc32(typ+payload)!=crc:
            raise ValueError("PNG chunk checksum failed")
        i+=12+n
        if typ==b"IHDR":
            w,h,depth,color,compression,kind,interlace=struct.unpack(">IIBBBBB",payload)
            if (depth,compression,kind,interlace)!=(8,0,0,0) or color not in (2,6):
                raise ValueError("Expected a still, RGB or RGBA 8-bit PNG")
            size=(w,h,3 if color==2 else 4)
            if w*h>24_000_000:
                raise ValueError("Unexpected fixture pixel count")
        if typ==b"IDAT":
            compressed.append(payload)
        if typ==b"IEND":
            break
    if size is None or typ!=b"IEND":
        raise ValueError("Incomplete PNG")
    w,h,channels=size
    stride=w*channels
    raw=zlib.decompress(b"".join(compressed))
    if len(raw)!=h*(stride+1):
        raise ValueError("Unexpected PNG row storage")
    prev=bytes(stride)
    result=bytearray()
    for i in range(0,len(raw),stride+1):
        mode=raw[i]
        row=bytearray(raw[i+1:i+stride+1])
        for j in range(stride):
            left=row[j-channels] if j>=channels else 0
            up=prev[j]
            prior=prev[j-channels] if j>=channels else 0
            if mode==0: continue
            if mode==1: delta=left
            elif mode==2: delta=up
            elif mode==3: delta=(left+up)//2
            elif mode==4:
                p=left+up-prior
                a,b,c=abs(p-left),abs(p-up),abs(p-prior)
                delta=left if a<=b and a<=c else up if b<=c else prior
            else: raise ValueError("Unknown PNG row filter")
            row[j]=(row[j]+delta)&255
        result.extend(row)
        prev=row
    return bytes(result)


def write_rgb(path, width, height, pixel):
    def chunk(kind, data):
        return (struct.pack(">I", len(data)) + kind + data
                + struct.pack(">I", zlib.crc32(kind + data)))

    rows = bytearray()
    for y in range(height):
        rows.append(0)
        for x in range(width):
            rows.extend(pixel(x, y))
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(rows))
        + chunk(b"IEND", b"")
    )
