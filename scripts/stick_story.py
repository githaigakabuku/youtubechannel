"""Original, low-memory, procedural stick-figure animation for YouCash.
Only named settings/actions are supported; there is no external media or code.
Pillow is optional and only imported when this visual mode is used.
"""
import math
import subprocess
import tempfile

from documentary_rhythm import rhythm_windows
from produce_episode import ProductionError

SETTINGS = ("home", "street", "cafe", "park", "bedroom")
ACTIONS = ("alone", "phone", "talk", "confront", "leave", "cry", "walk", "meet", "hug", "hold_hands")
W, H = 960, 540
INK = "#26383f"
COLORS = ("#d4794b", "#478c87")


def validate_storyboard(scene, required=False):
    shots = scene.get("storyboard")
    if shots is None and not required:
        return
    if not isinstance(shots, list) or not 1 <= len(shots) <= 40:
        raise ProductionError("Stick story needs 1–40 storyboard shots per scene")
    for shot in shots:
        if (not isinstance(shot, dict) or set(shot) != {"setting", "action"}
                or shot["setting"] not in SETTINGS or shot["action"] not in ACTIONS):
            raise ProductionError("Each storyboard shot needs a supported setting and action")


def figure(draw, x, y, scale, color, pose, phase, facing=1):
    # Coordinates are rig-local, not copied from another animation.
    def pt(a, b):
        return (round(x+a*scale), round(y+b*scale))
    def line(points, fill=INK, width=7):
        draw.line([pt(*p) for p in points], fill=fill, width=max(2, round(width*scale)), joint="curve")
    def oval(rect, fill, outline=None, width=3):
        a,b,c,d = rect
        draw.ellipse([pt(a,b),pt(c,d)], fill=fill, outline=outline, width=max(1,round(width*scale)))
    walking = math.sin(phase*2*math.pi)*25 if pose in ("walk", "leave", "meet") else 0
    bob = -abs(walking)*.13
    oval((-40,106,40,119), "#d6c8b6")
    # Two legs, articulated arms, round head, distinctive colored torso.
    line([(0,55),(13+walking,80),(19+walking*1.25,109)])
    line([(0,55),(-13-walking,79),(-19-walking*1.25,109)])
    line([(0,-15),(0,56)], color, 13)
    oval((-27,-64+bob,27,-10+bob), "#fff7df", INK, 5)
    blink = (phase % 1) > .94
    eye_y = -40+bob
    for ex in (-8, 9):
        if blink:
            line([(ex-3,eye_y),(ex+3,eye_y)], INK, 2)
        else:
            oval((ex-2,eye_y-2,ex+2,eye_y+3), INK)
    sad = pose in ("cry", "confront", "phone")
    if sad:
        line([(-8,-23+bob),(0,-28+bob),(8,-23+bob)], INK, 2)
    else:
        line([(-8,-28+bob),(0,-23+bob),(8,-28+bob)], INK, 2)
    if pose == "phone":
        line([(0,4),(-18*facing,29),(20*facing,17)])
        line([(0,7),(22*facing,33),(28*facing,16)])
        a,b = pt(22*facing-6,1); c,d = pt(22*facing+13,23)
        draw.rounded_rectangle((a,b,c,d),radius=3,fill="#354a55",outline=INK,width=2)
        draw.line([pt(22*facing-2,5),pt(22*facing+8,5)],fill="#a8dcd5",width=2)
    elif pose in ("talk", "confront", "meet", "hug", "hold_hands"):
        reach = 48 if pose in ("hug","hold_hands") else 35+5*math.sin(phase*2*math.pi)
        line([(0,4),(22*facing,22),(reach*facing,13 if pose!="hold_hands" else 45)])
        line([(0,5),(-17*facing,34),(-23*facing,48)])
    elif pose == "cry":
        line([(0,5),(18,15),(14,-20)])
        line([(0,5),(-20,17),(-14,-21)])
        oval((12,-32,16,-21), "#75b6d9")
    else:
        line([(0,4),(-17,24),(-23-walking*.6,47)])
        line([(0,4),(17,24),(23+walking*.6,47)])


def frame(setting, action, phase, layout, focus):
    from PIL import Image, ImageDraw
    image = Image.new("RGB", (W,H), "#f5ead7" if setting != "bedroom" else "#e3dfed")
    d = ImageDraw.Draw(image)
    d.rectangle((0,394,W,H),fill="#e9dcc8" if setting!="bedroom" else "#d1cadf")
    d.line((0,394,W,394),fill="#c9bda9",width=3)
    if setting in ("park","street"):
        d.ellipse((758,36,846,124), fill="#f4cb77")
        for x in (85,850):
            d.rectangle((x-7,240,x+7,394),fill="#a68f74")
            for dx,dy in ((-42,-10),(0,-35),(40,0)):
                d.ellipse((x+dx-47,202+dy-47,x+dx+47,202+dy+47),fill="#acc0a3")
        if setting=="street":
            d.rectangle((185,180,315,394),fill="#d6b8a2")
            d.rectangle((645,155,775,394),fill="#c5c4b8")
            for x in (208,257,667,718):
                d.rectangle((x,205,x+23,241),fill="#faf1da")
        else:
            d.rounded_rectangle((385,343,575,362),radius=4,fill="#af8f6c")
            d.rectangle((404,362,414,392),fill="#af8f6c")
            d.rectangle((546,362,556,392),fill="#af8f6c")
    else:
        d.rounded_rectangle((60,66,280,234),radius=8,fill="#d2e3df",outline="#bca688",width=5)
        d.line((170,70,170,230),fill="#bca688",width=4)
        d.line((65,150,276,150),fill="#bca688",width=4)
        if setting=="cafe":
            d.rounded_rectangle((640,230,890,251),radius=6,fill="#c49b79")
            d.rectangle((752,251,768,394),fill="#b28d70")
            d.rounded_rectangle((690,203,732,230),radius=4,fill="#fcf4df")
        elif setting=="bedroom":
            d.rounded_rectangle((650,256,900,375),radius=15,fill="#bba9c4")
            d.rounded_rectangle((662,265,750,296),radius=10,fill="#fff4e4")
        else:
            d.rounded_rectangle((665,258,900,374),radius=16,fill="#bfcec0")
            d.rounded_rectangle((675,273,758,327),radius=12,fill="#a9bcae")
            d.rounded_rectangle((763,273,890,327),radius=12,fill="#a9bcae")
    # Camera switches: establishing, protagonist close, partner close.
    duo = action in ("talk","confront","meet","hug","hold_hands")
    sep = 142 if action in ("hug","hold_hands") else 235
    movement = 30*math.sin(phase*2*math.pi) if action in ("walk","leave") else 0
    x1 = W/2-sep/2 if duo else W/2
    x2 = W/2+sep/2
    s = 1.55
    if focus == "takeaway":
        x1 -= 28
    elif focus == "popup" and duo:
        x2 += 25
    if action=="confront":
        d.line((480,195,458,237,486,230,468,270),fill="#c96956",width=6)
    figure(d,x1+movement,222,s,COLORS[0],action,phase,1)
    if duo:
        figure(d,x2,222,s,COLORS[1],"talk" if action=="confront" else action,phase+.25,-1)
    # Visible focus changes use camera crops; keep feet/head and caption zone.
    if focus == "takeaway":
        crop=(45,15,915,504)
        image=image.crop(crop).resize((W,H),Image.Resampling.LANCZOS)
    elif focus == "popup":
        crop=(25,0,935,512)
        image=image.crop(crop).resize((W,H),Image.Resampling.LANCZOS)
    if layout == 1 and focus == "heading":
        crop=(115,33,845,444)
        image=image.crop(crop).resize((W,H),Image.Resampling.LANCZOS)
    elif layout == 2 and focus == "heading":
        crop=(55,0,905,478)
        image=image.crop(crop).resize((W,H),Image.Resampling.LANCZOS)
    return image


def encode(scene, audio, directory, temporary, seconds, raw_seconds, fps, offset, beat, loop):
    try:
        from PIL import Image
    except ImportError as exc:
        raise ProductionError("Stick story needs Pillow: install pillow in the existing Piper environment") from exc
    validate_storyboard(scene, required=True)
    windows=list(rhythm_windows(offset,seconds,beat,loop))
    shots=scene["storyboard"]
    rate=1 if fps==1 else 12 if fps==24 else 10
    tempo=raw_seconds/seconds
    command=["ffmpeg","-nostdin","-v","error","-y","-f","rawvideo","-pixel_format","rgb24",
             "-video_size",f"{W}x{H}","-framerate",str(rate),"-i","pipe:0","-i",str(audio),
             "-filter_threads","1","-vf",f"scale=1280:720:flags=bicubic,fps={fps},format=yuv420p",
             "-af",f"atempo={tempo:.9f},aresample=48000,apad,atrim=duration={seconds}",
             "-t",str(seconds),"-c:v","libx264","-preset","ultrafast","-threads","2","-crf","23",
             "-c:a","aac","-b:a","96k","-ac","2","-movflags","+faststart",str(temporary)]
    with tempfile.TemporaryFile() as log:
        proc=subprocess.Popen(command,cwd=directory,stdin=subprocess.PIPE,stdout=subprocess.DEVNULL,stderr=log)
        try:
            wi=0
            for i in range(seconds*rate):
                t=i/rate
                while wi+1<len(windows) and t>=windows[wi].end:
                    wi+=1
                w=windows[wi]
                shot=shots[min(len(shots)-1,int(w.start*len(shots)/seconds))]
                image=frame(shot["setting"],shot["action"],t/1.8,w.layout,w.focus)
                proc.stdin.write(image.tobytes())
            proc.stdin.close()
            code=proc.wait()
        except BaseException:
            proc.kill()
            proc.wait()
            if proc.stdin and not proc.stdin.closed:
                try:
                    proc.stdin.close()
                except OSError:
                    pass
            raise
        if code:
            log.seek(0)
            raise ProductionError("Stick animation encoding failed: "+log.read().decode(errors="replace")[-1000:])
