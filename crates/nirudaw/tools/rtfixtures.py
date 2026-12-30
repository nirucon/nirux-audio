#!/usr/bin/env python3
"""Generated NIRURIG fixtures: standard WaveNet NAM models with random
weights (the cost of a real capture, none of its sound) and a decaying
noise cabinet IR. Usage: rtfixtures.py OUTDIR"""
import json, math, random, struct, sys, os
out = sys.argv[1]; os.makedirs(out, exist_ok=True)
DIL = [1,2,4,8,16,32,64,128,256,512]
def classic(ch):
    h = ch//2
    return {"layers":[
      {"input_size":1,"condition_size":1,"head_size":h,"channels":ch,"kernel_size":3,"dilations":DIL,"activation":"Tanh","gated":False,"head_bias":False},
      {"input_size":ch,"condition_size":1,"head_size":1,"channels":h,"kernel_size":3,"dilations":DIL,"activation":"Tanh","gated":False,"head_bias":True}],
      "head":None,"head_scale":0.02}
def count(cfg):
    n=0
    for a in cfg["layers"]:
        ch=a["channels"]; n+=ch*a["input_size"]
        for _ in a["dilations"]:
            n+=ch*ch*a["kernel_size"]+ch   # dilated conv
            n+=ch*a["condition_size"]       # mixin
            n+=ch*ch+ch                     # 1x1
        n+=a["head_size"]*ch+(a["head_size"] if a["head_bias"] else 0)
    return n+1
def model(path, ch, seed):
    cfg=classic(ch); r=random.Random(seed); s=0.25/math.sqrt(ch)
    w=[round(r.uniform(-1,1)*s,6) for _ in range(count(cfg))]
    json.dump({"version":"0.5.4","architecture":"WaveNet","config":cfg,"weights":w,
               "sample_rate":48000,"metadata":{"name":"generated","loudness":-20.0}},open(path,"w"))
    return len(w)
print("standard", model(f"{out}/std-amp.nam",16,1))
print("standard", model(f"{out}/std-pedal.nam",16,2))
print("standard", model(f"{out}/std-bass.nam",16,3))
def wav(path, n, seed, rate=48000):
    r=random.Random(seed); x=[r.uniform(-1,1)*math.exp(-i/(rate*0.02)) for i in range(n)]
    data=b"".join(struct.pack("<f",v) for v in x)
    hdr=b"RIFF"+struct.pack("<I",36+len(data))+b"WAVEfmt "+struct.pack("<IHHIIHH",16,3,1,rate,rate*4,4,32)+b"data"+struct.pack("<I",len(data))
    open(path,"wb").write(hdr+data)
wav(f"{out}/cab-200ms.wav", 9600, 4)
wav(f"{out}/cab-500ms.wav", 24000, 5)
