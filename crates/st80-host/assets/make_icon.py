from PIL import Image, ImageDraw
G=64  # pixel grid
S=16  # each grid pixel = 16 px -> 1024
g=Image.new('1',(G,G),1)  # 1=white
px=g.load()
# desktop: Smalltalk-style grey dither (checker, every other pixel)
for y in range(G):
    for x in range(G):
        px[x,y]= 0 if (x+y)%2==0 and (y%2==0) else 1
def rect(x0,y0,x1,y1,fill):
    for y in range(y0,y1+1):
        for x in range(x0,x1+1): px[x,y]=fill
def box(x0,y0,x1,y1):
    rect(x0,y0,x1,y1,1)
    for x in range(x0,x1+1): px[x,y0]=0; px[x,y1]=0
    for y in range(y0,y1+1): px[x0,y]=0; px[x1,y]=0
# back window with label tab
rect(11,9,29,14,0)            # black label tab
box(11,14,46,40)
for x in range(13,44,1):
    if x%2==0: pass
for yy in (18,22,26,30,34):    # lines of "text"
    rect(14,yy,14+ (yy*7)%20+8,yy,0)
# front window with label tab
rect(19,24,37,29,0)
box(19,29,54,55)
# glyphs 5x7
F={'s':["     ","     "," ####","#    "," ### ","    #","#### "],
   't':["  #  ","  #  "," ####","  #  ","  #  ","  #  ","   ##"],
   '8':[" ### ","#   #","#   #"," ### ","#   #","#   #"," ### "],
   '0':[" ### ","#   #","#  ##","# # #","##  #","#   #"," ### "]}
x=23
for ch in "st80":
    for r,row in enumerate(F[ch]):
        for c,v in enumerate(row):
            if v=='#': px[x+c,37+r]=0
    x+=7
# white text in label tabs: tiny marks
for xx in range(13,27,2): px[xx,11]=1; px[xx,12]=1 if xx%4==1 else 0
for xx in range(21,35,2): px[xx,26]=1; px[xx,27]=1 if xx%4==1 else 0
# cursor arrow (classic 1-bit) near front window
arrow=["#      ","##     ","#.#    ","#..#   ","#...#  ","#....# ","#..### ","#.#    ","##     "]
for r,row in enumerate(arrow):
    for c,v in enumerate(row):
        if v=='#': px[47+c,45+r]=0
        elif v=='.': px[47+c,45+r]=1
big=g.convert('RGBA').resize((G*S,G*S),Image.NEAREST)
# macOS icon shape: 824x824 rounded square centered, radius ~185
mask=Image.new('L',(1024*4,1024*4),0)
d=ImageDraw.Draw(mask)
d.rounded_rectangle((100*4,100*4,924*4,924*4),radius=185*4,fill=255)
mask=mask.resize((1024,1024),Image.LANCZOS)
out=Image.new('RGBA',(1024,1024),(0,0,0,0))
out.paste(big,(0,0),mask)
# thin dark outline
ol=Image.new('L',(4096,4096),0); d=ImageDraw.Draw(ol)
d.rounded_rectangle((100*4,100*4,924*4,924*4),radius=185*4,outline=255,width=24)
ol=ol.resize((1024,1024),Image.LANCZOS)
black=Image.new('RGBA',(1024,1024),(40,40,40,255))
out.paste(black,(0,0),ol)
out.save('/tmp/icon/st80.png')
out.resize((256,256),Image.LANCZOS).save('/tmp/icon/st80_256.png')
