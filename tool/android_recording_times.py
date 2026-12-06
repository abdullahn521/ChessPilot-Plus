"""Export recorded frame times from an Android 15 screenrecord MP4.

The Winscope v2 sample stores elapsed-realtime nanoseconds. ffprobe supplies
video presentation times in seconds. Fail if the tracks cannot be paired.
"""
import csv
import json
from pathlib import Path
import struct
import subprocess
import sys


def boxes(data):
    offset = 0
    while offset + 8 <= len(data):
        size, kind = struct.unpack_from(">I4s", data, offset)
        header = 8
        if size == 1:
            size, = struct.unpack_from(">Q", data, offset + 8)
            header = 16
        if size == 0:
            size = len(data) - offset
        if size < header or size > len(data) - offset:
            raise ValueError("Invalid MP4 box size")
        yield kind, data[offset + header:offset + size]
        offset += size


def metadata_samples(path):
    # Some ffprobe versions omit zero-duration mett packets. Read their actual
    # sample offsets and sizes; never search arbitrary video bytes for magic.
    import mmap
    with path.open("rb") as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as mp4:
        data = memoryview(mp4)
        def samples():
            for kind, moov in boxes(data):
                if kind != b"moov":
                    continue
                for kind, trak in boxes(moov):
                    if kind != b"trak":
                        continue
                    table = trak
                    for name in (b"mdia", b"minf", b"stbl"):
                        table = dict(boxes(table))[name]
                    fields = dict(boxes(table))
                    if bytes(fields[b"stsd"][12:16]) != b"mett":
                        continue
                    size, count = struct.unpack_from(">II", fields[b"stsz"], 4)
                    if count != 1:
                        continue
                    if not size:
                        size, = struct.unpack_from(">I", fields[b"stsz"], 12)
                    offsets = fields.get(b"co64", fields.get(b"stco"))
                    if offsets is None or struct.unpack_from(">I", offsets, 4)[0] != 1:
                        continue
                    offset, = struct.unpack_from(">Q" if b"co64" in fields else ">I", offsets, 8)
                    yield bytes(data[offset:offset + size])
        try:
            return list(samples())
        finally:
            data.release()


def frame_times(path):
    # AOSP frameworks/av/cmds/screenrecord/screenrecord.cpp, writeWinscopeMetadata.
    probe = subprocess.check_output([
        "ffprobe", "-v", "error", "-show_packets", "-show_streams",
        "-show_entries", "stream=index,codec_type:packet=stream_index,pos,size,pts_time",
        "-of", "json", str(path),
    ])
    media = json.loads(probe)
    kinds = {s["index"]: s["codec_type"] for s in media["streams"]}
    frames = sorted(float(p["pts_time"]) for p in media["packets"]
                    if kinds[p["stream_index"]] == "video")
    for sample in metadata_samples(path):
        if not sample.startswith(b"#VV1NSC0PET1ME2#"):
            continue
        version, wall_offset, count = struct.unpack_from("<IqI", sample, 16)
        if version != 2 or count != len(frames) or len(sample) != 32 + 8 * count:
            raise ValueError("Video packets and Winscope v2 timestamps do not match")
        times = [ns for (ns,) in struct.iter_unpack("<Q", sample[32:])]
        if any(first >= second for first, second in zip(times, times[1:])):
            raise ValueError("Unordered screenrecord timestamps")
        return [(i, pts, ns, ns + wall_offset)
                for i, (pts, ns) in enumerate(zip(frames, times))]
    raise ValueError("No Winscope v2 track; capture-clock correlation unavailable")


if __name__ == "__main__":
    rows = frame_times(Path(sys.argv[1]))
    writer = csv.writer(sys.stdout)
    writer.writerow(("frame_index", "video_pts_s", "elapsed_realtime_ns", "approx_unix_ns"))
    writer.writerows(rows)
