#!/usr/bin/env python3
"""Create original narrated documentary chapters locally, then join or register them in YouCash.

Uses FFmpeg + FFprobe and offline Flite or an explicitly installed Piper model.
No web downloads, paid calls, stock assets, music, approval or publishing.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import threading
import time
import uuid
import hashlib
import json
import math
from pathlib import Path
import re
import shutil
import subprocess
import sys
import textwrap
import wave

from produce_episode import YouCash, ProductionError, safe_id, required_text
from documentary_rhythm import rhythm_filters, validate_rhythm
from package_export import package_export
from stick_story import validate_storyboard, encode as encode_stick_story

# The v1 producer's exact revision is retained for speech cache compatibility.
# Bump this explicit audio revision if the speech synthesis/chunking changes.
AUDIO_REVISION = "632bff7ac8aa36a4a6990a4310764542e87f97278a31951cd0c28d137681a786"


def run(args, cwd=None):
    result = subprocess.run(args, cwd=cwd, check=False, capture_output=True, text=True)
    if result.returncode:
        raise ProductionError(f"{args[0]} failed: {result.stderr[-1500:]}")
    return result.stdout


def duration(path):
    return float(run(["ffprobe", "-v", "error", "-show_entries", "format=duration",
                      "-of", "default=noprint_wrappers=1:nokey=1", str(path)]).strip())


def fingerprint(data):
    return hashlib.sha256(json.dumps(data, sort_keys=True, ensure_ascii=False).encode()).hexdigest()


def file_sha(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def atomic_json(path, value):
    temp = path.with_suffix(".tmp")
    temp.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    temp.replace(path)


def read_plan(path):
    plan = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(plan, dict):
        raise ProductionError("Documentary plan must be an object")
    title = required_text(plan.get("title"), "title", 120, utf8_bytes=True)
    hook = required_text(plan.get("hook"), "hook", 100)
    target = plan.get("target_seconds")
    if type(target) is not int or not 20 <= target <= 3600:
        raise ProductionError("target_seconds must be a whole number between 20 and 3600")
    scenes = plan.get("scenes")
    if not isinstance(scenes, list) or not 1 <= len(scenes) <= 120:
        raise ProductionError("Provide 1–120 scenes")
    for scene in scenes:
        if not isinstance(scene, dict):
            raise ProductionError("Scenes must be objects")
        for name, limit in (("chapter", 60), ("heading", 78), ("takeaway", 145), ("narration", 6000)):
            scene[name] = required_text(scene.get(name), name, limit)
        validate_storyboard(scene)
        if len(scene["narration"].split()) < 15:
            raise ProductionError("Each scene needs substantive original narration")
    plan.update(title=title, hook=hook)
    return plan


def speech_chunks(text, max_chars=160):
    # Each subtitle is generated as its own spoken WAV; timings come from real
    # audio durations, not evenly guessed positions across the entire script.
    tokens = re.findall(r"[^.!?]+[.!?]*", " ".join(text.split()))
    chunks = []
    for token in tokens:
        for line in textwrap.wrap(token.strip(), max_chars, break_long_words=False, break_on_hyphens=False):
            if len(line) > 180:
                raise ProductionError("Narration contains a word too long for captions")
            if line:
                chunks.append(line)
    return chunks


def wav_seconds(path):
    """Fast, validated local PCM duration; retain FFprobe's 6-decimal precision."""
    with wave.open(str(path),"rb") as wav:
        frames=wav.getnframes()
        if frames<=0 or wav.getframerate()<=0:
            raise ValueError("Empty speech WAV")
        wav.setpos(frames-1)
        if len(wav.readframes(1))!=wav.getnchannels()*wav.getsampwidth():
            raise ValueError("Truncated speech WAV")
        return round(frames/wav.getframerate(),6)


def voice_wav(text, directory, backend, model):
    directory.mkdir(parents=True, exist_ok=True)
    path = directory / "speech.wav"
    # Cache directory key includes narration, backend, model and producer code.
    if path.exists():
        try:
            if wav_seconds(path) > 0:
                return path
        except (OSError, EOFError, ValueError, wave.Error):
            pass
    (directory / "speech.txt").write_text(text, encoding="utf-8")
    tmp = directory / "speech-tmp.wav"
    if backend == "piper":
        with (directory / "speech.txt").open("rb") as stdin:
            result = subprocess.run(["piper", "--model", str(model), "--output_file", str(tmp)],
                                    stdin=stdin, capture_output=True)
        if result.returncode:
            raise ProductionError("Piper synthesis failed: " + result.stderr.decode(errors="replace")[-600:])
    else:
        run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
             "flite=textfile=speech.txt:voice=slt", "-ar", "16000", "-ac", "1", "speech-tmp.wav"], directory)
    if wav_seconds(tmp) <= 0:
        raise ProductionError("Speech synthesis produced no audio")
    tmp.replace(path)
    return path


def make_scene_audio(scene, cache, backend, model, signature):
    scene_key = fingerprint([signature, scene["narration"]])
    directory = cache / scene_key
    directory.mkdir(parents=True, exist_ok=True)
    cues = []
    files = []
    offset = 0.0
    for index, chunk in enumerate(speech_chunks(scene["narration"])):
        path = voice_wav(chunk, directory / f"cue-{index:03}", backend, model)
        seconds = wav_seconds(path)
        cues.append({"text": chunk, "start": offset, "end": offset + seconds})
        offset += seconds
        files.append(path)
    # All pieces come from one voice and have consistent PCM settings.
    combined = directory / "scene.wav"
    temporary = directory / "scene-tmp.wav"
    with wave.open(str(temporary), "wb") as out:
        settings = None
        for path in files:
            with wave.open(str(path), "rb") as wav:
                params = (wav.getnchannels(), wav.getsampwidth(), wav.getframerate())
                if settings is None:
                    settings = params
                    out.setnchannels(params[0])
                    out.setsampwidth(params[1])
                    out.setframerate(params[2])
                if settings != params:
                    raise ProductionError("Speech pieces have different PCM formats")
                out.writeframes(wav.readframes(wav.getnframes()))
    temporary.replace(combined)
    return combined, cues, offset


def allocate_seconds(lengths, target):
    total = sum(lengths)
    if not total or not 0.60 <= total / target <= 1.35:
        raise ProductionError(f"Natural narration is {total:.0f}s for a {target}s target. Revise script/target instead of padding or extreme voice stretching.")
    # Cumulative rounding preserves exact target without drifting chapter clocks.
    bounds = [0]
    running = 0
    for length in lengths:
        running += length
        bounds.append(round(running / total * target))
    times = [b - a for a, b in zip(bounds, bounds[1:])]
    if min(times) < 2:
        raise ProductionError("A scene is too short")
    return times


def scene_video(scene, index, total, audio, seconds, raw_seconds, directory, fps, signature,
                *, visual_mode="static", offset=0, cues=(), beat=3, loop=20):
    directory.mkdir(parents=True, exist_ok=True)
    out = directory / "scene.mp4"
    key = fingerprint([signature, scene, index, total, seconds, raw_seconds, fps, file_sha(audio),
                       visual_mode, offset, cues, beat, loop])
    marker = directory / "scene.json"
    if out.exists() and marker.exists():
        try:
            record = json.loads(marker.read_text())
            if record == {"key": key, "sha256": file_sha(out)} and abs(duration(out) - seconds) < 0.12:
                return out
        except (OSError, ValueError, ProductionError):
            pass
    if visual_mode == "stick":
        temporary = directory / "scene-tmp.mp4"
        encode_stick_story(scene, audio, directory, temporary, seconds, raw_seconds, fps, offset, beat, loop, cues)
        if abs(duration(temporary) - seconds) > 0.12:
            raise ProductionError("Stick scene duration mismatch")
        temporary.replace(out)
        atomic_json(marker, {"key": key, "sha256": file_sha(out)})
        return out
    if visual_mode in ("rhythm", "motion"):
        graph = rhythm_filters(scene,index,total,directory,offset,seconds,raw_seconds,cues,beat,loop)
        # Keep per-second source graphics cheap. The standard frame rate is
        # applied after layout changes and popups; no timing edits to audio.
        # The original 1fps layout renderer stays in place. Animate within
        # its focus windows without moving the audio/caption clock or adding
        # extra cuts. Mild centered push-in preserves the safe reading area.
        if visual_mode == "motion" and fps > 1:
            phase = f"mod(mod(on/{fps}+{offset},{loop}),{beat})/{beat}"
            graph += (f",zoompan=z='1+0.02*({phase})':"
                      f"x='iw/2-iw/zoom/2':y='ih/2-ih/zoom/2':"
                      f"d={fps}:s=1280x720:fps={fps}")
        else:
            graph += f",fps={fps}"
        (directory / "rhythm.ffgraph").write_text(graph + ",format=yuv420p",encoding="utf-8")
        video_input = ["-f", "lavfi", "-i", "color=c=0x111F2C:s=1280x720:r=1"]
        video_filter = ["-filter_script:v", "rhythm.ffgraph"]
    else:
        # Original vector-like documentary title cards, no downloaded visuals.
        for name, content in {
            "chapter": f"REAL QUESTIONS  /  {scene['chapter'].upper()}",
            "heading": textwrap.fill(scene["heading"], 28),
            "takeaway": textwrap.fill(scene["takeaway"], 47),
            "counter": f"STORY {index + 1:02} / {total:02}",
        }.items():
            (directory / f"{name}.txt").write_text(content, encoding="utf-8")
        accent = "0xF0B35E" if index % 2 == 0 else "0x70C9B4"
        filters = (
            f"drawbox=x=0:y=0:w=1280:h=12:color={accent}:t=fill,"
            "drawbox=x=58:y=88:w=1164:h=2:color=0x415061:t=fill,"
            f"drawbox=x=58:y=145:w=12:h=285:color={accent}:t=fill,"
            "drawtext=textfile=chapter.txt:expansion=none:fontsize=24:fontcolor=0xB4C7D5:x=58:y=42,"
            "drawtext=textfile=heading.txt:expansion=none:fontsize=59:fontcolor=white:x=106:y=152:line_spacing=11,"
            "drawtext=textfile=takeaway.txt:expansion=none:fontsize=30:fontcolor=0xCFDBE4:x=106:y=445:line_spacing=9,"
            f"drawbox=x=58:y=659:w=1164:h=5:color=0x415061:t=fill,"
            f"drawbox=x=58:y=659:w={round(1164*(index+1)/total)}:h=5:color={accent}:t=fill,"
            "drawtext=textfile=counter.txt:expansion=none:fontsize=18:fontcolor=0xB4C7D5:x=58:y=680"
        )
        # A static graphic only needs rendering once. FFmpeg then repeats the frame
        # at the chosen video rate, saving expensive per-frame drawing.
        run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
             "color=c=0x111F2C:s=1280x720:r=1", "-vf", filters,
             "-frames:v", "1", "-threads", "1", "card.png"], directory)
        video_input = ["-loop", "1", "-framerate", "1", "-i", "card.png"]
        video_filter = ["-vf", f"fps={fps},format=yuv420p"]
    tempo = raw_seconds / seconds
    temporary = directory / "scene-tmp.mp4"
    run(["ffmpeg", "-nostdin", "-v", "error", "-y", *video_input,
         "-i", str(audio), "-filter_threads", "1", *video_filter,
         "-af", f"atempo={tempo:.9f},aresample=48000,apad,atrim=duration={seconds}",
         "-t", str(seconds), "-c:v", "libx264", "-preset", "ultrafast", "-threads", "2",
         "-crf", "23", "-c:a", "aac", "-b:a", "96k", "-ac", "2", "-movflags", "+faststart",
         temporary.name], directory)
    if abs(duration(temporary) - seconds) > 0.12:
        raise ProductionError("Scene duration mismatch")
    temporary.replace(out)
    atomic_json(marker, {"key": key, "sha256": file_sha(out)})
    return out


def timestamp(seconds):
    ms = round(seconds * 1000)
    return f"{ms//3600000:02}:{ms//60000%60:02}:{ms//1000%60:02},{ms%1000:03}"


def register_master(plan, master, cues, seconds, port):
    # Use source registration instead of copying/uploading a multi-gigabyte
    # documentary. Existing studio trusted local folder rules still apply.
    api = YouCash(port)
    project = api.request("POST", "/api/projects", {
        "title": plan["title"], "channel_profile": "documentary", "target_duration": seconds
    })
    pid = safe_id(project["id"], "project ID")
    base = f"/api/projects/{pid}"
    source = api.request("POST", base + "/sources", {"path": str(master)})
    aid = safe_id(source["asset_id"], "asset ID")
    # Leave rights unresolved: the user must review/confirm the asset using
    # the existing Asset library before the renderer or publisher will run.
    timeline = {"version":1, "project_id":pid,
                "output":{"width":1920, "height":1080, "fps":30, "duration_seconds":seconds},
                "hook": plan["hook"], "segments":[{"asset_id":aid,"source_in":0,"source_out":seconds,
                "timeline_start":0,"timeline_end":seconds}], "captions": cues, "music_asset_id":None,
                "style":{"caption_color":"#FFFFFF","caption_position":"lower","caption_size":42}}
    api.request("PUT", base + "/timeline", timeline)
    return pid


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--plan", required=True, type=Path)
    parser.add_argument("--output-dir", required=True, type=Path)
    parser.add_argument("--voice", choices=["flite", "piper"], default="flite")
    parser.add_argument("--piper-model", type=Path)
    parser.add_argument("--fps", choices=[1, 24, 30], type=int, default=24,
                        help="1 = fast editable storyboard draft; 24/30 = regular video")
    parser.add_argument("--max-tempo-deviation", type=float, default=None, help="Optional maximum natural speech duration deviation from target (e.g. 0.10)")
    parser.add_argument("--preview-scenes", type=int, default=0)
    parser.add_argument("--visual-mode", choices=["rhythm","motion","static","stick"], default="rhythm")
    parser.add_argument("--workers",type=int,default=1,help="Parallel scene encoders (1–4); keep low on small laptops")
    parser.add_argument("--visual-beat",type=int,default=3,help="Seconds between focus changes (default 3)")
    parser.add_argument("--visual-loop",type=int,default=20,help="Seconds between layout changes (default 20)")
    parser.add_argument("--zip", action="store_true", help="Package even small exports; large exports are packaged automatically")
    parser.add_argument("--no-zip", action="store_true", help="Do not create a transfer archive")
    parser.add_argument("--zip-part-mib", type=int, default=0, help="Optional independent split ZIPs of this size (MiB)")
    parser.add_argument("--register", action="store_true", help="Register draft in existing YouCash (rights remain unresolved)")
    parser.add_argument("--port", type=int, default=3000)
    parser.add_argument("--progress-id", default=None, help=argparse.SUPPRESS)
    args = parser.parse_args(argv)
    plan = read_plan(args.plan)
    validate_rhythm(args.visual_beat,args.visual_loop)
    if not 1<=args.workers<=4:
        raise ProductionError("Choose 1–4 scene workers")
    if args.zip and args.no_zip or args.no_zip and args.zip_part_mib or not 0 <= args.zip_part_mib <= 512:
        raise ProductionError("Choose a valid ZIP policy; part size 1–512 MiB or 0")
    if args.preview_scenes < 0:
        raise ProductionError("--preview-scenes must be nonnegative")
    scenes = plan["scenes"][:args.preview_scenes] if args.preview_scenes else plan["scenes"]
    if args.visual_mode == "stick":
        for scene in scenes:
            validate_storyboard(scene, required=True)
    model = args.piper_model.resolve() if args.piper_model else None
    if args.voice == "piper":
        if not shutil.which("piper") or not model or not model.is_file():
            raise ProductionError("Install Piper and supply a licensed local --piper-model")
    model_config = Path(str(model)+".json") if model else None
    audio_signature = [AUDIO_REVISION, run(["ffmpeg", "-version"]).splitlines()[0], args.voice,
                 file_sha(model) if args.voice == "piper" else None,
                 file_sha(model_config) if model_config and model_config.is_file() else None]
    visual_signature = [file_sha(Path(__file__)),file_sha(Path(__file__).with_name("documentary_rhythm.py")),file_sha(Path(__file__).with_name("stick_story.py")),file_sha(Path(__file__).with_name("story_cinema.py")),audio_signature]
    root = args.output_dir.resolve()
    root.mkdir(parents=True, exist_ok=True)
    cache = root / ".chapters"
    cache.mkdir(exist_ok=True)
    progress_id = args.progress_id or str(uuid.uuid4())
    progress_lock = threading.Lock()
    completed, rendered_seconds = 0, 0
    def progress(stage, count=0, seconds=0, target_seconds=None):
        atomic_json(root / "progress.json", {"run_id": progress_id, "stage": stage,
                    "completed": count, "total": len(scenes), "rendered_seconds": seconds,
                    "target_seconds": target_seconds, "updated_at": int(time.time())})
    progress("narration")
    sounds, subtitle_lists, lengths = [], [], []
    for i, scene in enumerate(scenes):
        print(f"Speech {i+1}/{len(scenes)}: {scene['heading']}", flush=True)
        sound, cues, length = make_scene_audio(scene, cache, args.voice, model, audio_signature)
        sounds.append(sound)
        subtitle_lists.append(cues)
        lengths.append(length)
        progress("narration", i+1)
    target = round(sum(lengths)) if args.preview_scenes else plan["target_seconds"]
    if not (2 if args.preview_scenes else 20) <= target <= 3600:
        raise ProductionError("Preview duration must be 2–3600s; full episodes 20–3600s")
    if args.max_tempo_deviation is not None:
        if not 0 <= args.max_tempo_deviation <= 0.4:
            raise ProductionError("max-tempo-deviation must be between 0 and 0.4")
        if abs(sum(lengths) / target - 1) > args.max_tempo_deviation:
            raise ProductionError(f"Natural narration is {sum(lengths):.0f}s for {target}s. Revise the script or target rather than stretching speech.")
    times = allocate_seconds(lengths, target)
    captions, chapter_starts, tasks = [], [], []
    offset = 0
    for i, (scene, audio, raw, seconds, cues) in enumerate(zip(scenes, sounds, lengths, times, subtitle_lists)):
        if not chapter_starts or chapter_starts[-1]["chapter"] != scene["chapter"]:
            chapter_starts.append({"chapter": scene["chapter"], "start_seconds": offset})
        directory = cache / f"video-{fingerprint([scene,i,len(scenes),seconds,args.fps,visual_signature,args.visual_mode,offset,args.visual_beat,args.visual_loop])}"
        tasks.append((i,scene,audio,raw,seconds,cues,directory,offset))
        for cue in cues:
            start = round(offset + cue["start"] / raw * seconds, 3)
            end = round(min(offset + seconds, offset + cue["end"] / raw * seconds), 3)
            if end > start:
                captions.append({"text":cue["text"], "start":start, "end":end})
        offset += seconds

    progress("rendering", target_seconds=target)

    def render_task(task):
        nonlocal completed, rendered_seconds
        i,scene,audio,raw,seconds,cues,directory,offset=task
        print(f"Scene {i+1}/{len(scenes)} ({seconds}s)",flush=True)
        video = scene_video(scene,i,len(scenes),audio,seconds,raw,directory,args.fps,visual_signature,
                           visual_mode=args.visual_mode,offset=offset,cues=cues,beat=args.visual_beat,loop=args.visual_loop)
        with progress_lock:
            completed += 1
            rendered_seconds += seconds
            progress("rendering", completed, rendered_seconds, target)
        return video

    # map preserves chronological order even when jobs finish out of order.
    if args.workers==1:
        files=[render_task(task) for task in tasks]
    else:
        with ThreadPoolExecutor(max_workers=args.workers) as pool:
            files=list(pool.map(render_task,tasks))
    progress("joining", completed, rendered_seconds, target)
    # All paths below cache are internally generated portable names. Relative
    # concat paths allow strict FFmpeg safe mode even in spaces-containing roots.
    listing = root / "chapters.txt"
    listing.write_text("".join(f"file '{p.relative_to(root).as_posix()}'\n" for p in files), encoding="utf-8")
    master = root / ("preview.mp4" if args.preview_scenes else "documentary.mp4")
    temporary = root / "master-tmp.mp4"
    run(["ffmpeg", "-nostdin", "-v", "error", "-y", "-f", "concat", "-safe", "0", "-i",
         str(listing), "-c", "copy", "-t", str(target), "-movflags", "+faststart", str(temporary)])
    if abs(duration(temporary) - target) > 0.12:
        raise ProductionError("Master duration differs from plan")
    temporary.replace(master)
    master.with_suffix(".srt").write_text("\n\n".join(
        f"{i}\n{timestamp(c['start'])} --> {timestamp(c['end'])}\n{c['text']}"
        for i,c in enumerate(captions, 1))+"\n", encoding="utf-8")
    report = {"title": plan["title"], "duration_seconds":target, "source":str(master),
              "sha256":file_sha(master), "voice":args.voice, "fps":args.fps,
              "visual_mode":args.visual_mode,"visual_beat_seconds":args.visual_beat,
              "visual_loop_seconds":args.visual_loop,
              "natural_speech_seconds":sum(lengths), "chapters":chapter_starts,
              "caption_file":str(master.with_suffix(".srt")), "sources":plan.get("sources", []),
              "status":"draft_requires_rights_and_editorial_review"}
    atomic_json(root / "manifest.json", report)
    if args.register:
        report["project_id"] = register_master(plan, master, captions, target, args.port)
        atomic_json(root / "manifest.json", report)
    if not args.no_zip and (args.zip or args.zip_part_mib or master.stat().st_size >= 20*1024*1024):
        progress("packaging", completed, rendered_seconds, target)
        paths=package_export(master,[master.with_suffix(".srt"),args.plan.resolve(),root/"manifest.json"],
                             root/(master.stem+"-transfer.zip"),args.zip_part_mib)
        report["transfer_archives"]=[str(p) for p in paths]
        atomic_json(root/"manifest.json",report)
    progress("ready", completed, rendered_seconds, target)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    try:
        main()
    except (ProductionError, OSError, ValueError, KeyError) as exc:
        sys.exit(f"Documentary production stopped: {exc}")
