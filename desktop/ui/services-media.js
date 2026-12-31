"use strict";

function comfyGraph(checkpoint,positive,negative,resolution,steps,seed){
  if(!checkpoint)throw Error(tr("Загрузите список моделей и выберите контрольную точку."));
  if(!positive.trim())throw Error(tr("Добавьте описание изображения."));
  if(!Number.isInteger(steps)||steps<1||steps>80)throw Error(tr("Укажите от 1 до 80 шагов."));
  const [width,height]=resolution.split(" × ").map(Number);
  const clip=text=>({class_type:"CLIPTextEncode",inputs:{text,clip:["4",1]}});
  return {
    3:{class_type:"KSampler",inputs:{model:["4",0],seed,steps,cfg:7,sampler_name:"euler",scheduler:"normal",
      denoise:1,positive:["6",0],negative:["7",0],latent_image:["5",0]}},
    4:{class_type:"CheckpointLoaderSimple",inputs:{ckpt_name:checkpoint}},
    5:{class_type:"EmptyLatentImage",inputs:{width,height,batch_size:1}},
    6:clip(positive.trim()),7:clip(negative.trim()),
    8:{class_type:"VAEDecode",inputs:{samples:["3",0],vae:["4",2]}},
    9:{class_type:"SaveImage",inputs:{filename_prefix:"Mecode",images:["8",0]}}
  };
}

// whisper-server accepts uncompressed PCM, mono, 16 kHz without ffmpeg.
function encodeWave(samples){
  const n=samples.length*2;
  const buf=new ArrayBuffer(44+n), view=new DataView(buf);
  const tag=(i,s)=>{for(const c of s)view.setUint8(i++,c.charCodeAt(0));};
  const u32=(i,v)=>view.setUint32(i,v,true),u16=(i,v)=>view.setUint16(i,v,true);
  tag(0,"RIFF");u32(4,36+n);tag(8,"WAVE");tag(12,"fmt ");u32(16,16);
  u16(20,1);u16(22,1);u32(24,16000);u32(28,32000);u16(32,2);u16(34,16);
  tag(36,"data");u32(40,n);
  for(let i=0;i<samples.length;i++){
    const s=Math.max(-1,Math.min(1,samples[i]));
    view.setInt16(44+2*i,Math.round(s*(s<0?32768:32767)),true);
  }
  return buf;
}

// Звук в том виде, какой ждёт распознавание: один канал, 16 кГц.
const readyWave="audio/wav;rate=16000";
async function speechWave(sound){
  const mono=new OfflineAudioContext(1,Math.max(1,Math.ceil(sound.duration*16000)),16000);
  const source=mono.createBufferSource();
  source.buffer=sound;
  source.connect(mono.destination);
  source.start();
  return encodeWave((await mono.startRendering()).getChannelData(0));
}
// Движок окна в Linux не умеет MediaRecorder: создать его можно, а запись не начнётся. Там она собирается из самих
// отсчётов, и кодеки системы не нужны.
class WaveRecorder{
  state="inactive";mimeType=readyWave;parts=[];
  constructor(stream){this.stream=stream;}
  start(){
    const ctx=this.ctx=new AudioContext(),tap=ctx.createScriptProcessor(4096,1,1);
    tap.onaudioprocess=event=>{if(this.state==="recording")this.parts.push(event.inputBuffer.getChannelData(0).slice());};
    ctx.createMediaStreamSource(this.stream).connect(tap);
    tap.connect(ctx.destination); // без выхода движок звук не отдаёт
    ctx.resume().catch(()=>{});
    this.state="recording";
  }
  stop(){
    if(this.state!=="recording")return;
    this.state="inactive";
    void this.finish().catch(error=>this.onerror?.(error));
  }
  async finish(){
    const length=this.parts.reduce((sum,part)=>sum+part.length,0),sound=new AudioBuffer({length:Math.max(1,length),sampleRate:this.ctx.sampleRate});
    this.ctx.close().catch(()=>{});
    let at=0;
    for(const part of this.parts){sound.copyToChannel(part,0,at);at+=part.length;}
    this.ondataavailable?.({data:new Blob([await speechWave(sound)],{type:readyWave})});
    this.onstop?.();
  }
}
const voiceRecorder=stream=>globalThis.MECODE_OS==="linux"?new WaveRecorder(stream):new MediaRecorder(stream);
async function prepareSpeech(blob){
  if(!blob || !blob.size || blob.size>40*1024*1024)throw Error(tr("Выберите непустое аудио до 40 МБ."));
  let wav=blob;
  if(blob.type!==readyWave){
    const ctx=new OfflineAudioContext(1,1,16000);
    const decoded=await ctx.decodeAudioData(await blob.arrayBuffer()).catch(()=>{throw Error(tr("Не удалось прочитать запись. Попробуйте WAV или MP3."));});
    if(decoded.duration>600)throw Error(tr("Выберите запись до 10 минут."));
    wav=await speechWave(decoded);
  }
  return new Promise((resolve,reject)=>{
    const reader=new FileReader();
    reader.onload=()=>resolve(reader.result.split(",")[1]);
    reader.onerror=()=>reject(Error(tr("Ошибка кодирования записи")));
    reader.readAsDataURL(new Blob([wav],{type:"audio/wav"}));
  });
}
