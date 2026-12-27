"use strict";
require('./window-context.js');
const {test}=require("node:test");
const assert=require("node:assert/strict");
const vm=require("node:vm"),fs=require("node:fs"),path=require("node:path");
const media=vm.createContext({});
vm.runInContext(fs.readFileSync(path.resolve(__dirname,"../ui/services-media.js"),"utf8"),media);

test("ComfyUI links the checkpoint, prompts, sampler, decoder and a single output",()=>{
  const graph=media.comfyGraph("sample.safetensors"," test ","bad","768 × 512",20,42);
  assert.equal(graph[4].inputs.ckpt_name,"sample.safetensors");
  assert.equal(graph[6].inputs.text,"test");
  assert.equal(graph[7].inputs.text,"bad");
  assert.equal(graph[3].inputs.seed,42);
  assert.equal(graph[5].inputs.width,768);
  assert.equal(graph[5].inputs.height,512);
  assert.equal(graph[5].inputs.batch_size,1);
  assert.equal(graph[9].class_type,"SaveImage");
  for(const node of Object.values(graph)){
    for(const input of Object.values(node.inputs)){
      if(Array.isArray(input))assert.ok(graph[input[0]]);
    }
  }
  assert.throws(()=>media.comfyGraph("","x","","512 × 512",2,4));
  assert.throws(()=>media.comfyGraph("a"," ","","512 × 512",2,4));
  assert.throws(()=>media.comfyGraph("a","x","","512 × 512",81,4));
});

test("Speech PCM16 header, signed samples and clipping",()=>{
  const buf=Buffer.from(media.encodeWave([-2,-1,0,0.5,1,1.5]));
  assert.equal(buf.toString("ascii",0,4),"RIFF");
  assert.equal(buf.readUInt32LE(4),buf.length-8);
  assert.equal(buf.toString("ascii",8,16),"WAVEfmt ");
  assert.equal(buf.readUInt16LE(20),1);
  assert.equal(buf.readUInt16LE(22),1);
  assert.equal(buf.readUInt32LE(24),16000);
  assert.equal(buf.readUInt32LE(28),32000);
  assert.equal(buf.readUInt16LE(34),16);
  assert.equal(buf.readUInt32LE(40),12);
  assert.deepEqual(Array.from({length:6},(_,i)=>buf.readInt16LE(44+2*i)),[-32768,-32768,0,16384,32767,32767]);
});
