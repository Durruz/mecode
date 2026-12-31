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

test("without MediaRecorder the voice is collected from samples and needs no codecs", async () => {
  // Так ведёт себя окно в Linux: MediaRecorder есть, но создать его нельзя.
  let tap;
  const node = {connect() {}};
  Object.assign(media, {
    Blob, queueMicrotask,
    MediaRecorder: class { constructor() { throw Error("unsupported"); } },
    AudioContext: class { sampleRate = 48000; destination = node; createMediaStreamSource() { return node; } createScriptProcessor() { return tap = {connect() {}}; } resume() { return Promise.resolve(); } close() { return Promise.resolve(); } },
    AudioBuffer: class { constructor({length, sampleRate}) { this.data = new Float32Array(length); this.duration = length / sampleRate; } copyToChannel(part, _, at) { this.data.set(part, at); } },
    OfflineAudioContext: class {
      constructor(_, length) { this.length = length; }
      createBufferSource() { return this.source = {connect() {}, start() {}}; }
      // Каждый третий отсчёт: из 48 кГц в 16.
      async startRendering() { return {getChannelData: () => Float32Array.from({length: this.length}, (_, i) => this.source.buffer.data[i * 3] ?? 0)}; }
    },
    FileReader: class { async readAsDataURL(blob) { this.result = "data:;base64," + Buffer.from(await new Blob([blob]).arrayBuffer()).toString("base64"); this.onload(); } }
  });
  const recorder = vm.runInContext("voiceRecorder({})", media), parts = [];
  recorder.ondataavailable = event => parts.push(event.data);
  const stopped = new Promise(done => { recorder.onstop = done; });
  recorder.start();
  assert.equal(recorder.state, "recording");
  for (const value of [0.5, -0.5]) tap.onaudioprocess({inputBuffer: {getChannelData: () => new Float32Array(4800).fill(value)}});
  recorder.stop();
  await stopped;
  tap.onaudioprocess({inputBuffer: {getChannelData: () => new Float32Array(9).fill(1)}});
  media.recorded = new Blob(parts, {type: recorder.mimeType});
  const wav = Buffer.from(await vm.runInContext("prepareSpeech(recorded)", media), "base64");
  assert.equal(wav.toString("latin1", 0, 4) + wav.readUInt32LE(24), "RIFF16000");
  assert.equal(wav.length, 44 + 3200 * 2, "0,2 секунды");
  assert.deepEqual([wav.readInt16LE(44), wav.readInt16LE(44 + 1600 * 2)], [16384, -16384]);
});
