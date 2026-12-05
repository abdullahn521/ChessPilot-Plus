from pathlib import Path
from cairosvg import svg2png
from io import BytesIO
from PIL import Image, ImageDraw, ImageFont
import chess
import chess.svg
import sys

root = Path(sys.argv[1])
root.mkdir(parents=True, exist_ok=True)
opening = chess.Board()
middle = chess.Board()
for san in ("e4", "e5", "Nf3", "Nc6", "Bb5", "a6", "Ba4", "Nf6"):
    middle.push_san(san)
endgame = chess.Board("6k1/5pp1/8/4K3/3P4/8/8/8 w - - 0 1")
scenes = [
    ("opening-sand",opening,False,"svg",1080,2340,924,78,550,("#efd9b5","#b88960"),"positive"),
    ("opening-green-flipped",opening,True,"svg",1440,3120,1088,160,720,("#eeeed2","#769656"),"positive"),
    ("midgame-blue",middle,False,"svg",1440,3120,856,230,1290,("#e8edf3","#5482a3"),"positive"),
    ("midgame-violet-flipped",middle,True,"glyph",1440,3120,1048,180,905,("#e2d7eb","#a08aae"),"positive"),
    ("endgame-bronze",endgame,False,"glyph",1080,2340,928,72,440,("#e5d2aa","#ad8056"),"positive"),
    ("endgame-landscape-flipped",endgame,True,"svg",2340,1080,792,180,118,("#b9d296","#518150"),"positive"),
    ("blocked-king",opening,False,"svg",1080,2340,960,60,560,("#eeeed2","#769656"),"negative"),
    ("two-boards",middle,False,"svg",1440,3120,880,280,200,("#e6dcc6","#41846d"),"negative"),
    ("blank",opening,False,"glyph",1080,2340,880,100,600,("#e6dcc6","#41846d"),"negative"),
]
font_path = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"

def diagram(board, flipped, artwork, size, colors):
    if artwork == "svg":
        svg = chess.svg.board(board, size=size, orientation=not flipped, coordinates=False,
                              colors={"square light":colors[0],"square dark":colors[1]})
        return Image.open(BytesIO(svg2png(bytestring=svg.encode()))).convert("RGB")
    pic = Image.new("RGB",(size,size))
    draw = ImageDraw.Draw(pic)
    scale = size//8
    font = ImageFont.truetype(font_path,int(scale*0.8))
    for y in range(8):
        for x in range(8):
            draw.rectangle((x*scale,y*scale,(x+1)*scale-1,(y+1)*scale-1),fill=colors[(x+y)%2])
            square = chess.square(7-x,y) if flipped else chess.square(x,7-y)
            piece = board.piece_at(square)
            if piece:
                symbol = piece.unicode_symbol()
                draw.text(((x+0.5)*scale,(y+0.52)*scale),symbol,font=font,anchor="mm",
                          fill=("#fff9ec" if piece.color else "#202020"),
                          stroke_width=1,stroke_fill="#202020")
    return pic

def rotate_placement(fen):
    return "/".join(r[::-1] for r in fen.split("/")[::-1])

with (root/"labels.tsv").open("w") as labels:
    for name,board,flipped,artwork,w,h,size,x,y,colors,polarity in scenes:
        frame = Image.new("RGB",(w,h),"#262734")
        if name != "blank":
            piece_image = diagram(board,flipped,artwork,size,colors)
            frame.paste(piece_image,(x,y))
            if name == "blocked-king":
                ImageDraw.Draw(frame).rectangle((x+size//2,y,x+5*size//8,y+size//8),fill="#554455")
            if name == "two-boards":
                frame.paste(piece_image,(x,y+size+170))
        (root/(name+".rgb")).write_bytes(frame.tobytes())
        fen=board.board_fen()
        expected=rotate_placement(fen) if flipped else fen
        print(name,w,h,x,y,size,expected,polarity,sep="\t",file=labels)
