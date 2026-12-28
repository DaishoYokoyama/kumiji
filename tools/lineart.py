"""Draws a line-art sample. It is our own drawing, so it is free of rights issues. Usage: python3 tools/lineart.py out.png"""
import sys
from PIL import Image, ImageDraw
import math
S = 4
img = Image.new("L", (900 * S, 900 * S), 255)
d = ImageDraw.Draw(img)
def curve(points, w=6, closed=False):
    out = []
    n = len(points)
    seg = n if closed else n - 1
    for i in range(seg):
        p = [points[(i + k) % n] if closed else points[min(max(i + k, 0), n - 1)] for k in (-1, 0, 1, 2)]
        for t in range(24):
            t /= 24
            out.append(tuple(S * 0.5 * (2*p[1][a] + (p[2][a]-p[0][a])*t + (2*p[0][a]-5*p[1][a]+4*p[2][a]-p[3][a])*t*t + (3*p[1][a]-p[0][a]-3*p[2][a]+p[3][a])*t**3) for a in (0, 1)))
    out.append(tuple(S * v for v in (points[0] if closed else points[-1])))
    d.line(out, fill=0, width=w * S, joint="curve")
def oval(cx, cy, rx, ry, w=6, fill=None):
    d.ellipse([S*(cx-rx), S*(cy-ry), S*(cx+rx), S*(cy+ry)], outline=0, width=w*S, fill=fill)
curve([(270,330),(255,150),(300,120),(370,230)]); curve([(630,330),(645,150),(600,120),(530,230)])
curve([(370,230),(450,212),(530,230)])
curve([(285,190),(300,165),(335,225)],4); curve([(615,190),(600,165),(565,225)],4)
curve([(270,330),(235,430),(250,540),(330,630),(450,665),(570,630),(650,540),(665,430),(630,330)])
curve([(262,400),(330,320),(400,390),(440,310),(500,390),(560,320),(638,400)])
curve([(250,540),(215,640),(225,740)]); curve([(650,540),(685,640),(675,740)])
oval(360,470,34,50); oval(540,470,34,50)
oval(368,455,12,18,2,0); oval(548,455,12,18,2,0)
curve([(320,405),(360,392),(400,405)]); curve([(500,405),(540,392),(580,405)])
curve([(405,570),(430,592),(450,570),(470,592),(495,570)])
curve([(290,560),(318,552)],4); curve([(296,578),(322,570)],4); curve([(610,560),(582,552)],4); curve([(604,578),(578,570)],4)
curve([(380,655),(370,720),(280,760),(220,880)]); curve([(520,655),(530,720),(620,760),(680,880)])
curve([(370,720),(450,775),(530,720)]); curve([(450,775),(450,880)],4)
curve([(410,745),(395,810),(450,790),(505,810),(490,745)])
img.resize((900, 900), Image.LANCZOS).save(sys.argv[1])
