#!/usr/bin/env python3
"""Replace narration on an original, finished video while preserving its video stream.
Use the original sentence-level SRT (not tiny animated phrase captions).
Never approves or publishes an output. Local Piper and FFmpeg only.
"""
import argparse
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import wave

from produce_episode import ProductionError, read_srt
from produce_documentary import run, wav_seconds

RATE = 48000
MAX_SECONDS = 3600


def probe_video(path):
    info = json.loads(run(["ffprobe", "-v", "error", "-select_streams", "v:0",
                           "-show_entries", "stream=duration,width,height", "-of", "json", str(path)]))
    try:
        stream = info["streams"][0]
        seconds = float(stream["duration"])
        if not math.isfinite(seconds) or not 0 < seconds <= MAX_SECONDS + .12:
            raise ValueError()
    except (IndexError, KeyError, TypeError, ValueError) as exc:
        raise ProductionError("Use a playable MP4 with a known video duration up to one hour.") from exc
    return seconds


def validate_cues(cues, seconds):
    """Absolute sample positions, never accumulate rounding drift."""
    total = round(seconds * RATE)
    if not cues or len(cues) > 10000:
        raise ProductionError("Provide a nonempty sentence SRT (at most 10,000 cues).")
    out = []
    last = 0
    for i, cue in enumerate(cues, 1):
        a, b = (float(cue[k]) for k in ("start", "end"))
        text = cue["text"].strip()
        if not math.isfinite(a) or not math.isfinite(b) or not text or len(text) > 6000:
            raise ProductionError(f"Invalid sentence cue {i}.")
        start, end = round(a * RATE), round(b * RATE)
        if start < last or end <= start or end > total:
            raise ProductionError(f"Cue {i} overlaps or exceeds the original video clock.")
        if end - start < int(.25 * RATE):
            raise ProductionError(f"Cue {i} is too short; use full sentence captions.")
        out.append((start, end, text))
        last = end
    return out


def load_piper(model):
    # Recent Piper uses piper_tts; older installations use piper.
    try:
        from piper_tts import PiperVoice
    except ModuleNotFoundError as exc:
        if exc.name != "piper_tts":
            raise
        try:
            from piper import PiperVoice
        except ImportError as old:
            raise ProductionError("Activate the Python environment containing piper-tts.") from old
    return PiperVoice.load(str(model))


def pcm_fit(raw, target, max_tempo, index):
    """Fit a sentence without cutting its active audio. Pad with silence as needed.
    Stay at natural speed for shorter cues; do not stretch short audio into a
    long pause. Speed up longer cues only within the configured limit.
    """
    length = wav_seconds(raw)
    budget = target / RATE
    # Leave a small tail margin when a sentence needs to be accelerated.
    if length > budget:
        tempo = max(1.0, length / max(budget - .025, budget * .96))
    else:
        tempo = 1.0
    for _ in range(3):
        if tempo > max_tempo + 1e-6:
            raise ProductionError(f"Cue {index} needs {tempo:.2f}x speed; limit {max_tempo:.2f}x. "
                                  "Keep the natural voice and rerender visuals/captions instead, "
                                  "or review a modest explicit --max-tempo increase.")
        try:
            pcm = subprocess.check_output(
                ["ffmpeg", "-nostdin", "-v", "error", "-i", str(raw), "-af",
                 f"atempo={tempo:.9f}", "-ac", "1", "-ar", str(RATE),
                 "-c:a", "pcm_s16le", "-f", "s16le", "-"],
                stderr=subprocess.PIPE)
        except subprocess.CalledProcessError as e:
            raise ProductionError("FFmpeg could not fit synthesized audio.") from e
        if len(pcm) % 2:
            raise ProductionError("Invalid PCM output.")
        n = len(pcm) // 2
        if n <= target:
            return pcm + b"\x00\x00" * (target - n), tempo, length, (target - n) / RATE
        tempo *= (n / target) * 1.012
    raise ProductionError(f"Cue {index} cannot fit without cutting speech.")


def stream_hash(path):
    return run(["ffmpeg", "-nostdin", "-v", "error", "-i", str(path), "-map", "0:v:0",
                "-c", "copy", "-f", "hash", "-hash", "sha256", "-"]).strip()


def revoice(video, captions, output, model, max_tempo=1.35, synth=None):
    video, captions, output = map(lambda p: Path(p).resolve(), (video, captions, output))
    if not (video.is_file() and captions.is_file()) or output.suffix.lower() != ".mp4":
        raise ProductionError("Provide an existing video, sentence SRT and new .mp4 output.")
    if output.exists() or output == video:
        raise ProductionError("Choose a new output filename; existing masters are never overwritten.")
    if not math.isfinite(max_tempo) or not 1.0 <= max_tempo <= 1.5:
        raise ProductionError("--max-tempo must be between 1.0 and 1.5.")
    seconds = probe_video(video)
    cues = validate_cues(read_srt(captions), seconds)
    output.parent.mkdir(parents=True, exist_ok=True)
    if synth is None:
        model = Path(model).expanduser().resolve()
        if not model.is_file() or not Path(str(model) + ".json").is_file():
            raise ProductionError("Supply a licensed local Piper .onnx and matching .onnx.json.")
        voice = load_piper(model)
        def synth(text, wav):
            with wave.open(str(wav), "wb") as wf:
                voice.synthesize_wav(text, wf)
    report = []
    with tempfile.TemporaryDirectory(prefix=".revoice-", dir=output.parent) as tmp:
        tmp = Path(tmp)
        speech = tmp / "speech.wav"
        joined = tmp / "narration.wav"
        pos = 0
        with wave.open(str(joined), "wb") as out:
            out.setnchannels(1)
            out.setsampwidth(2)
            out.setframerate(RATE)
            for i, (a, b, text) in enumerate(cues, 1):
                print(f"Narrating sentence {i}/{len(cues)}", flush=True)
                # New wav each time; no hidden source or stale cache.
                if speech.exists():
                    speech.unlink()
                synth(text, speech)
                fitted, tempo, natural, pad = pcm_fit(speech, b-a, max_tempo, i)
                out.writeframes(b"\x00\x00" * (a-pos))
                out.writeframes(fitted)
                pos = b
                report.append({"cue": i, "start": a/RATE, "end": b/RATE,
                               "natural_seconds": round(natural, 3),
                               "tempo": round(tempo, 3), "tail_silence": round(pad, 3)})
            out.writeframes(b"\x00\x00" * (round(seconds*RATE)-pos))
        candidate = tmp / "revoiced.mp4"
        run(["ffmpeg", "-nostdin", "-v", "error", "-i", str(video), "-i", str(joined),
             "-map", "0:v:0", "-map", "1:a:0", "-c:v", "copy", "-c:a", "aac",
             "-b:a", "128k", "-movflags", "+faststart", str(candidate)])
        if stream_hash(video) != stream_hash(candidate):
            raise ProductionError("Video packet hash changed. Output withheld.")
        if abs(probe_video(candidate)-seconds) > .04:
            raise ProductionError("Video duration changed. Output withheld.")
        # Atomic creation without clobbering an existing output.
        os.link(candidate, output)
    result = {"output": str(output), "video_stream_unchanged": True,
              "duration_seconds": seconds, "cues": len(cues),
              "timing": "Sentence boundaries preserved. Existing on-screen phrase timing remains approximate.",
              "status": "draft_requires_full_review", "sentence_fits": report}
    print(json.dumps({k:v for k,v in result.items() if k != "sentence_fits"}, indent=2))
    warnings = [r["cue"] for r in report if r["tempo"] > 1.15 or r["tail_silence"] > .6]
    if warnings:
        print("Review pace/pauses at sentence numbers:", ", ".join(map(str,warnings)))
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--video", required=True, type=Path)
    p.add_argument("--captions", required=True, type=Path)
    p.add_argument("--output", required=True, type=Path)
    p.add_argument("--model", type=Path, default=os.environ.get("YOUCASH_PIPER_MODEL"))
    p.add_argument("--max-tempo", type=float, default=1.35)
    args = p.parse_args()
    if not args.model:
        p.error("Supply --model or set YOUCASH_PIPER_MODEL.")
    try:
        revoice(args.video, args.captions, args.output, args.model, args.max_tempo)
    except (ProductionError, OSError, ValueError, RuntimeError, ImportError, EOFError, wave.Error, subprocess.SubprocessError) as exc:
        print(f"Revoice stopped: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
