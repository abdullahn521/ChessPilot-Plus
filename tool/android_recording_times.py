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
    with path.open("rb") as video:
        for packet in media["packets"]:
            if kinds[packet["stream_index"]] != "data":
                continue
            video.seek(int(packet["pos"]))
            if video.read(16) != b"#VV1NSC0PET1ME2#":
                continue
            version, wall_offset, count = struct.unpack("<IqI", video.read(16))
            if version != 2 or count != len(frames) or int(packet["size"]) != 32 + 8 * count:
                raise ValueError("Video packets and Winscope v2 timestamps do not match")
            times = [ns for (ns,) in struct.iter_unpack("<Q", video.read(8 * count))]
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
