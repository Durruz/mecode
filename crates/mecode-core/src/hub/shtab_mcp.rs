//! HQ-only capabilities. Never serialize a room, a message, the full snapshot or an access key here.
use super::{Hub,shared::{field,shared_action,task_text,uid}};
use crate::shtab::{Shtab,TaskStatus as Status,digest};
use anyhow::{Context,ensure,bail};
use chrono::{DateTime,Utc,Duration};
use serde_json::{Value,json};

pub(super) fn expire(d:&mut Shtab,now:DateTime<Utc>){
    let s=&mut d.shared;
    for t in &mut d.tasks {
        if t.status==Status::Working && s.active.contains_key(&t.id) && now-t.updated_at>=Duration::minutes(s.timeout){
            s.active.remove(&t.id);
            t.agent_id=None;t.status=Status::Queued;t.updated_at=now;
        }
    }
}
fn report(d:&mut Shtab,agent:&str,c:&Value,now:DateTime<Utc>)->anyhow::Result<Value>{
    let s=&mut d.shared;
    let state=field(c,"state",10)?;
    let revision=d.revision+1;
    let parent=c["parent"].as_str().filter(|v|!v.is_empty());
    let run=if state=="started"{
        let task=field(c,"task",64)?;
        let t=d.tasks.iter_mut().find(|t|t.id==task).context("task")?;
        ensure!(!s.pending.contains_key(task) && !s.chat_seq.contains_key(task));
        ensure!(t.agent_id.as_deref().is_none_or(|a|a==agent),"already claimed");
        if let Some(parent)=parent{
            ensure!(s.active.get(task).is_some_and(|id|id==parent));
            ensure!(s.runs.get(parent).is_some_and(|r|r["author"]==agent));
            let child=field(c,"child",64)?;
            if let Some((id,_))=s.runs.iter().find(|(_,r)|r["parent"]==parent && r["child"]==child){return Ok(json!({"run":id}));}
        }else{
            if let Some(id)=s.active.get(task){return Ok(json!({"run":id}));}
            ensure!(t.status==Status::Queued);
        }
        let id=uid();
        if parent.is_none(){
            t.agent_id=Some(agent.into());t.status=Status::Working;t.updated_at=now;
            s.active.insert(task.into(),id.clone());
        }
        s.runs.insert(id.clone(),json!({"author":agent,"task":task,"parent":parent,"child":c["child"].as_str(),"state":state,"at":now,"revision":revision}));
        id
    }else{
        ensure!(matches!(state,"waiting"|"done"|"error"));
        let id=field(c,"run",64)?;
        let r=s.runs.get_mut(id).context("missing start")?;
        ensure!(r["author"]==agent);
        if matches!(r["state"].as_str(),Some("done"|"error")){return Ok(json!({"run":id}));}
        let task=r["task"].as_str().context("task")?.to_owned();
        let text=field(c,"text",16000)?;
        let options=c["options"].as_array().cloned().unwrap_or_default();
        ensure!(options.len()<=12 && options.iter().all(|v|v.as_str().is_some_and(|s|s.len()<=500)));
        if state=="waiting" && r["text"]==text && r["options"].as_array()==Some(&options) && (r["state"]=="waiting" || r.get("answer").is_some()){
            return Ok(json!({"run":id}));
        }
        let current=s.active.get(&task).is_some_and(|v|v==id);
        if state=="waiting" {ensure!(current || r["parent"].is_string());}
        r["text"]=json!(text);r["options"]=json!(options);r["state"]=json!(state);r["at"]=json!(now);r["revision"]=json!(revision);
        if let Some(map)=r.as_object_mut(){map.remove("answer");}
        if state!="waiting"{
            s.results.entry(task.clone()).or_default().push(json!({"run":id,"author":agent,"text":text,"at":now,"late":!current && r["parent"].is_null(),"parent":r["parent"]}));
        }
        if current{
            let t=d.tasks.iter_mut().find(|t|t.id==task).context("task")?;
            t.status=match state{"waiting"=>Status::Waiting,"done"=>Status::Done,_=>Status::Review};
            t.updated_at=now;
            if state!="waiting"{s.active.remove(&task);}
        }
        id.into()
    };
    s.reports.insert(agent.into(),now);
    Ok(json!({"run":run}))
}

fn cloud(d:&Shtab,key:&str)->Option<String>{
    if key.len()!=64{return None;}
    let hash=digest(key);
    d.access.iter().find(|(_,v)|**v==hash).map(|(id,_)|id.clone())
}
impl Hub{
    pub(super) fn refresh_desk_time(&self){
        let now=Utc::now();
        let due={
            let d=self.shtab.lock().unwrap();
            d.tasks.iter().any(|t|t.status==Status::Working && d.shared.active.contains_key(&t.id) && now-t.updated_at>=Duration::minutes(d.shared.timeout))
        };
        if due{let _=self.change_desk(|d|{expire(d,now);Ok(())});}
    }
    pub fn hq_identity(&self,key:&str,local:bool)->Option<(String,bool)>{
        let room=if local {Some(self.hq_room(key.strip_prefix("hq-")?)?)}else{None};
        let d=self.shtab.lock().unwrap();
        let id=room.or_else(||cloud(&d,key))?;
        let mode=d.shared.permissions.get(&id)?;
        matches!(mode.as_str(),"read"|"write").then_some((id,mode=="write"))
    }
    pub fn hq_call(&self,key:&str,local:bool,tool:&str,c:&Value)->anyhow::Result<Value>{
        let (agent,_)=self.hq_identity(key,local).context("denied")?;
        self.refresh_desk_time();
        self.change_desk(|d|{
            if !local {ensure!(cloud(d,key).as_deref()==Some(agent.as_str()));}
            let s=&d.shared;
            let mode=s.permissions.get(&agent).context("permission")?;
            ensure!(matches!(mode.as_str(),"read"|"write"));
            ensure!(c.is_object() && ["author","agent","agent_id"].iter().all(|k|c.get(k).is_none()));
            let rev=c["revision"].as_u64().unwrap_or(0);
            let accepted=||s.memory.iter().filter(|m|m["accepted"]==true);
            match tool{
                "week"=>Ok(json!(s.week)),
                "list_files"=>Ok(json!(s.files)),
                "read_file"=>shared_action(&self.data_dir,d,"file_read",c,Some(&agent)),
                "memory"=>Ok(json!(accepted().collect::<Vec<_>>())),
                "hq"|"changes"=>{
                    let full=tool=="hq";
                    let tasks:Vec<_>=d.tasks.iter().filter(|t|full ||
                        (!s.pending.contains_key(&t.id) && t.agent_id.as_ref().is_none_or(|a|a==&agent) &&
                        d.task_rev.get(&t.id).copied().unwrap_or(1)>rev)).map(|t|{
                            let mut row=json!({"id":t.id,"title":t.title,"status":t.status,"assigned":t.agent_id,"author":s.authors.get(&t.id).map_or("user",String::as_str),"run":s.active.get(&t.id)});
                            // Длинный текст нужен только тому, кто может взять задачу: чужой зря занял бы контекст.
                            if let Some(text)=s.texts.get(&t.id).filter(|_|t.agent_id.as_ref().is_none_or(|a|a==&agent)){row["text"]=json!(text);}
                            row
                        }).collect();
                    let memory:Vec<_>=accepted().filter(|v|full || v["revision"].as_u64().unwrap_or(0)>rev).collect();
                    let answers:Vec<_>=s.runs.iter().filter(|(_,r)|r["author"]==agent && r["answer"].is_string() && (full||r["revision"].as_u64().unwrap_or(0)>rev)).map(|(k,r)|json!({"run":k,"answer":r["answer"]})).collect();
                    if !full && tasks.is_empty() && answers.is_empty() && memory.is_empty(){return Ok(json!({"revision":d.revision}));}
                    let mut data=json!({"revision":d.revision,"tasks":tasks,"memory":memory,"answers":answers});
                    if full {
                        data["agents"]=json!(s.profiles.iter().map(|p|json!({"id":p.id,"name":p.name,"job":p.job})).collect::<Vec<_>>());
                        data["week"]=json!(s.week);data["files"]=json!(s.files.keys().collect::<Vec<_>>());
                    }
                    Ok(data)
                }
                _ if mode!="write"=>bail!("read only"),
                "messages"=>Ok(super::talk::inbox(&mut d.shared,&agent,c["message"].as_str())),
                "reply"=>super::talk::reply(&mut d.shared,&agent,c),
                "add_task"=>shared_action(&self.data_dir,d,"add_task",c,Some(&agent)),
                "propose_note"=>shared_action(&self.data_dir,d,"note",c,Some(&agent)),
                "propose_event"=>shared_action(&self.data_dir,d,"propose",c,Some(&agent)),
                "write_file"=>shared_action(&self.data_dir,d,"file_write",c,Some(&agent)),
                "take_task"=>report(d,&agent,&json!({"state":"started","task":c["task"]}),Utc::now()),
                "report"=>report(d,&agent,c,Utc::now()),
                "update_task"=>{
                    let t=d.tasks.iter_mut().find(|t|t.id==c["task"]).context("task")?;
                    ensure!(t.agent_id.as_deref()==Some(&agent) && t.status==Status::Queued && !s.pending.contains_key(&t.id));
                    let (title,text)=task_text(c["title"].as_str().unwrap_or_default())?;
                    t.title=title;t.updated_at=Utc::now();
                    let id=t.id.clone();
                    match text {Some(text)=>{d.shared.texts.insert(id,text);} None=>{d.shared.texts.remove(&id);}}
                    Ok(Value::Null)
                }
                _=>bail!("unknown tool")
            }
        })
    }
}
