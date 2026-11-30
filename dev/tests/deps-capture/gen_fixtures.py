#!/usr/bin/env python3
"""Temporary (prompt 22): regenerates the decode fixtures. Usage: gen_fixtures.py OUT_DIR"""
import math, random, struct, subprocess, sys, wave
from pathlib import Path

out = Path(sys.argv[1]); out.mkdir(parents=True, exist_ok=True)
RATE, N = 44100, 3 * 44100

def signal(ch, lead=0):
    """A log sweep plus impulses at irregular positions, so any shift is unambiguous."""
    rnd = random.Random(7)
    spikes = {rnd.randrange(200, N - 200): rnd.choice((0.9, -0.9)) for _ in range(23)}
    k = N / RATE / math.log(8000 / 100)
    frames = []
    for i in range(N):
        v = 0.0 if i < lead else 0.35 * math.sin(2 * math.pi * 100 * k * (math.exp(i / RATE / k) - 1))
        v += spikes.get(i, 0.0) if i >= lead else 0.0
        frames.append([v * (1.0 if c == 0 else 0.6) for c in range(ch)])
    return frames

def source(name, ch, lead=0):
    path = out / name
    with wave.open(str(path), "wb") as w:
        w.setnchannels(ch); w.setsampwidth(3); w.setframerate(RATE)
        w.writeframes(b"".join(struct.pack("<i", int(max(-1, min(1, s)) * 8388607))[:3]
                               for f in signal(ch, lead) for s in f))
    return path

srcdir = out / "_src"; srcdir.mkdir(exist_ok=True)
stereo, mono, silent = (source("_src/stereo.wav", 2), source("_src/mono.wav", 1),
                        source("_src/silent.wav", 2, lead=RATE // 2))
TAGS = ["-metadata", "title=Fix Title", "-metadata", "artist=Fix Artist", "-metadata", "album=Fix Album"]

def ff(name, src, *args, tags=False):
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", str(src), "-map_metadata", "-1", *args,
                    *(TAGS if tags else []), "-fflags", "+bitexact", "-flags:a", "+bitexact",
                    str(out / name)], check=True)

MP3 = ["-c:a", "libmp3lame", "-b:a", "128k"]
BARE = ["-id3v2_version", "0", "-write_id3v1", "0"]
for tag, src in (("", stereo), ("_mono", mono)):
    ff(f"mp3_xing{tag}.mp3", src, *MP3, *BARE)
    ff(f"mp3_noxing{tag}.mp3", src, *MP3, *BARE, "-write_xing", "0")
    ff(f"m4a_aac{tag}.m4a", src, "-c:a", "aac", "-b:a", "128k")
    ff(f"adts_aac{tag}.aac", src, "-c:a", "aac", "-b:a", "128k")
    ff(f"vorbis{tag}.ogg", src, "-c:a", "libvorbis", "-q:a", "5")
ff("mp3_vbr.mp3", stereo, "-c:a", "libmp3lame", "-q:a", "4", *BARE)
ff("mp3_22k.mp3", stereo, "-ar", "22050", *MP3, *BARE)
for suffix, extra in (("", []), ("_noxing", ["-write_xing", "0"])):
    ff(f"mp3_silent_start{suffix}.mp3", silent, *MP3, *BARE, *extra)
ff("mp3_id3v2.mp3", stereo, *MP3, "-id3v2_version", "3", tags=True)
ff("mp3_id3v2_4.mp3", stereo, *MP3, "-id3v2_version", "4", tags=True)
ff("mp3_id3v1.mp3", stereo, *MP3, "-id3v2_version", "0", "-write_id3v1", "1", tags=True)
ff("mp3_id3v2_noxing.mp3", stereo, *MP3, "-write_xing", "0", tags=True)

def id3v1(title, artist, album):
    return b"TAG" + b"".join(s.encode().ljust(30, b"\0") for s in (title, artist, album)) + bytes(35)
(out / "mp3_id3v2_v1_differ.mp3").write_bytes(
    (out / "mp3_id3v2.mp3").read_bytes() + id3v1("V1 Title", "V1 Artist", "V1 Album"))

ff("m4a_tagged.m4a", stereo, "-c:a", "aac", "-b:a", "128k", tags=True)
ff("m4a_faststart.m4a", stereo, "-c:a", "aac", "-b:a", "128k", "-movflags", "+faststart")
ff("vorbis_tagged.ogg", stereo, "-c:a", "libvorbis", "-q:a", "5", tags=True)
for bits, codec in (("16", "flac"), ("24", "flac")):
    ff(f"flac{bits}.flac", stereo, "-c:a", codec, "-sample_fmt", "s16" if bits == "16" else "s32")
ff("flac_tagged.flac", stereo, "-c:a", "flac", tags=True)
ff("flac_mono.flac", mono, "-c:a", "flac")
ff("aiff16.aiff", stereo, "-c:a", "pcm_s16be")
ff("aiff_tagged.aiff", stereo, "-c:a", "pcm_s24be", "-write_id3v2", "1", tags=True)
for name, codec in (("wav16", "pcm_s16le"), ("wav24", "pcm_s24le"), ("wavf32", "pcm_f32le")):
    ff(f"{name}.wav", stereo, "-c:a", codec)
ff("wav_tagged.wav", stereo, "-c:a", "pcm_s16le", tags=True)
ff("wav_mono.wav", mono, "-c:a", "pcm_s16le")

for name in ("mp3_xing.mp3", "mp3_noxing.mp3", "mp3_id3v2.mp3", "flac16.flac", "vorbis.ogg",
             "wav16.wav", "m4a_faststart.m4a", "adts_aac.aac", "aiff16.aiff"):
    data = (out / name).read_bytes()
    stem, ext = name.rsplit(".", 1)
    (out / f"trunc_{stem}.{ext}").write_bytes(data[: len(data) * 6 // 10 + 7])
for p in srcdir.iterdir():
    p.unlink()
srcdir.rmdir()
print(len(list(out.iterdir())), "fixtures")
