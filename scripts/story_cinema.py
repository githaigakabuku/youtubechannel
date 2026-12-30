"""Bounded original camera, mood lighting and phone inserts for stick stories."""
from functools import lru_cache

W,H=960,540


def camera_crop(image, center, width, progress):
    from PIL import Image
    progress=max(0.0,min(1.0,progress))
    ease=progress*progress*(3-2*progress)
    w=min(W,width*(1-.055*ease))
    h=w*H/W
    x=max(0,min(W-w,center[0]-w/2))
    y=max(0,min(H-h,center[1]-h/2))
    return image.transform((W,H),Image.Transform.EXTENT,(x,y,x+w,y+h),Image.Resampling.BICUBIC)


def phone_insert(base):
    from PIL import ImageDraw, ImageFilter
    image=base.filter(ImageFilter.GaussianBlur(5))
    d=ImageDraw.Draw(image)
    # Invented notification graphic, not anyone's actual messages.
    d.rounded_rectangle((335,50,625,458),radius=34,fill="#283a4b",outline="#182631",width=6)
    d.rounded_rectangle((354,80,606,421),radius=20,fill="#dbe8ee")
    d.rounded_rectangle((377,144,584,222),radius=12,fill="#fff9ec")
    d.ellipse((390,158,424,192),fill="#d18e76")
    for n,w in enumerate((117,125,92)):
        d.rounded_rectangle((438,158+n*16,438+w,165+n*16),radius=3,fill="#84939d")
    d.ellipse((560,133,577,150),fill="#c96c61")
    d.rounded_rectangle((454,63,506,72),radius=4,fill="#62717c")
    d.rounded_rectangle((447,437,513,443),radius=3,fill="#9facb4")
    return image


@lru_cache(maxsize=1)
def vignette():
    from PIL import Image
    mask=Image.new("L",(W,H))
    data=[]
    for y in range(H):
        for x in range(W):
            r=((x-W/2)/(W/2))**2+((y-H/2)/(H/2))**2
            data.append(int(min(135,max(0,(r-.24)*42))))
    mask.putdata(data)
    return mask


@lru_cache(maxsize=6)
def lighting(mood):
    from PIL import Image
    colors={"warm":((244,179,98),.11), "golden":((242,161,65),.23),
            "overcast":((115,145,169),.18), "cold":((84,126,168),.29),
            "night":((29,47,84),.48), "rain":((74,104,133),.34)}
    color,amount=colors[mood]
    return Image.new("RGB",(W,H),color),amount,Image.new("RGB",(W,H),(25,30,48))


def light_scene(image,mood,phase):
    from PIL import Image,ImageDraw
    tint,amount,dark=lighting(mood)
    image=Image.blend(image,tint,amount)
    image=Image.composite(dark,image,vignette())
    if mood=="rain":
        d=ImageDraw.Draw(image,"RGBA")
        for n in range(42):
            x=(n*193+int(phase*38))%W
            y=(n*97+int(phase*147))%H
            d.line((x,y,x-8,y+27),fill=(210,230,245,95),width=2)
    return image


def cinematic_view(image,action,phase,layout,focus,mood,camera,progress,duo,x1,x2):
    if camera=="auto":
        camera=("wide","medium","close")[("heading","takeaway","popup").index(focus)]
        if layout==1 and focus=="heading":
            camera="pan"
        if layout==2 and focus=="heading":
            camera="two_shot" if duo else "medium"
    elif focus=="takeaway" and camera=="wide":
        camera="medium"
    elif focus=="popup" and camera in ("medium","two_shot"):
        camera="close"
    elif focus=="heading" and camera=="close" and layout==2:
        camera="medium"
    if camera=="detail" and action=="phone":
        image=phone_insert(image)
    elif camera=="detail" and action in ("wait","draw","hold_hands","pack","hug"):
        # Focus on tea, a sketch, or joined hands rather than feet.
        center=(480 if duo or action=="wait" else x1,315 if action=="wait" else 265)
        image=camera_crop(image,center,460,progress)
    else:
        widths={"wide":960,"medium":720,"close":460,"two_shot":800,"pan":840,"detail":570}
        if camera=="close":
            center=(x1 if not duo or focus!="popup" else x2,156)
        elif camera=="pan":
            center=(480+65*(2*progress-1),260)
        else:
            center=(480 if duo else x1,265)
        image=camera_crop(image,center,widths[camera],progress)
    if mood=="auto":
        mood={"cry":"cold","confront":"cold","leave":"overcast","hug":"golden","hold_hands":"golden"}.get(action,"warm")
    return light_scene(image,mood,phase)
