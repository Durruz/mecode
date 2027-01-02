//! Shared HQ operations. The caller supplies the identity, never the tool arguments.
use super::Hub;
use crate::shtab::{Shtab,Task,TaskStatus as Status,MAX_TASKS};
use anyhow::{Context,ensure,bail};
use chrono::{DateTime,Utc};
use serde_json::{Value,json};
use std::path::{Path,PathBuf};
use uuid::Uuid;

pub(super) fn uid()->String { Uuid::new_v4().simple().to_string() }
pub(super) fn field<'a>(v:&'a Value,k:&str,n:usize)->anyhow::Result<&'a str>{
    let s=v[k].as_str().unwrap_or_default().trim();
    ensure!(!s.is_empty() && s.chars().count()<=n,"invalid field: {k}");
    Ok(s)
}
/// Дольше этого задачу не принимаем: молча резать текст человека нельзя.
const TASK_CHARS:usize=100_000;
/// Заголовок для доски и полный текст, если в заголовок он не вошёл.
pub(super) fn task_text(raw:&str)->anyhow::Result<(String,Option<String>)>{
    let text=raw.trim();
    ensure!(!text.is_empty(),"invalid field: title");
    let count=text.chars().count();
    ensure!(count<=TASK_CHARS,"task_too_long");
    if count<=300 && !text.contains(['\n','\r']){return Ok((text.into(),None));}
    let start:String=text.lines().next().unwrap_or_default().chars().take(120).collect();
    Ok((format!("{}…",start.trim_end()),Some(text.into())))
}
fn safe_entry(p:&Path)->anyhow::Result<std::fs::Metadata>{
    let m=p.symlink_metadata()?;
    ensure!(!m.is_symlink());
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        ensure!(m.file_attributes()&0x400==0);
    }
    Ok(m)
}
fn files(root:&Path)->anyhow::Result<PathBuf>{
    let mut dir=root.to_owned();
    for part in ["shtab","files"]{
        dir.push(part);
        if !dir.try_exists()? {std::fs::create_dir(&dir)?;}
        ensure!(safe_entry(&dir)?.is_dir());
    }
    Ok(dir)
}
fn version_path(dir:&Path,id:&str)->anyhow::Result<PathBuf>{
    ensure!(id.len()==32 && id.bytes().all(|c|c.is_ascii_hexdigit()));
    Ok(dir.join(format!("{id}.txt")))
}
fn read(dir:&Path,id:&str)->anyhow::Result<String>{
    let path=version_path(dir,id)?;
    let m=safe_entry(&path)?;
    ensure!(m.is_file() && m.len()<=1_048_576);
    #[cfg(unix)] { use std::os::unix::fs::MetadataExt; ensure!(m.nlink()==1); }
    Ok(std::fs::read_to_string(path)?)
}
pub(super) fn shared_action(root:&Path,d:&mut Shtab,op:&str,c:&Value,agent:Option<&str>)->anyhow::Result<Value>{
    let user=agent.is_none();
    let author=agent.unwrap_or("user");
    let now=Utc::now();
    let revision=d.revision+1;
    let s=&mut d.shared;
    let id=c["id"].as_str().unwrap_or_default();
    match op {
        "note"|"edit_note"|"accept_note"|"remove_note"|"undo_note"=>{
            ensure!(user||op=="note");
            if op=="undo_note"{
                let undo=d.undo.take().context("nothing to undo")?;
                let key=&undo["id"];
                s.memory.retain(|v|v["id"]!=*key);
                if !undo["old"].is_null(){ensure!(s.memory.len()<200);s.memory.push(undo["old"].clone());}
                return Ok(Value::Null)
            }
            let key=if op=="note"{uid()}else{id.to_owned()};
            let old=s.memory.iter().find(|v|v["id"]==key).cloned();
            if user { d.undo=Some(json!({"id":key,"old":old})); }
            if op!="note"{ensure!(old.is_some());}
            if op=="remove_note"{s.memory.retain(|v|v["id"]!=key);}
            else if op=="accept_note"{
                let v=s.memory.iter_mut().find(|v|v["id"]==key).unwrap();
                v["accepted"]=json!(true);v["revision"]=json!(revision);
            }else{
                let text=field(c,"text",200)?;
                let low=text.to_lowercase();
                ensure!(!text.contains(['\n','\r']) && !low.split_whitespace().any(crate::shtab::looks_secret)
                    && !["пароль","password","api key","api_key","secret","токен","bearer ","private key","/shtab/mcp/"].iter().any(|k|low.contains(k)),"sensitive_note");
                s.memory.retain(|v|v["id"]!=key);
                ensure!(s.memory.len()<200,"memory_limit");
                s.memory.push(json!({"id":key,"text":text,"author":author,"at":now,"accepted":user,"revision":revision}));
            }
        }
        "file_read"|"file_write"|"file_remove"|"file_restore"=>{
            let name=field(c,"name",160)?;
            ensure!(name!="." && !name.contains("..") && !name.contains(['\\','/',':','\0']) && !name.chars().any(char::is_control),"file_name");
            let dir=files(root)?;
            let versions=s.files.entry(name.into()).or_default();
            if op=="file_remove"{ensure!(user);s.files.remove(name);return Ok(Value::Null);}
            let current=versions.last().and_then(|v|v["version"].as_str()).unwrap_or("");
            let base=c["version"].as_str().unwrap_or_default();
            let conflict=!versions.is_empty() && base!=current;
            let text=if op=="file_write" {
                ensure!(c["version"].is_string());
                c["text"].as_str().context("text")?.to_owned()
            }else{
                let v=if base.is_empty(){current}else{base};
                ensure!(versions.iter().any(|e|e["version"]==v));
                let text=read(&dir,v)?;
                if op=="file_read"{return Ok(json!({"version":v,"text":text}));}
                ensure!(user);text
            };
            ensure!(text.len()<=1_048_576 && !text.contains('\0'),"file_size");
            let version=uid();
            use std::io::Write;
            let mut f=std::fs::File::create_new(version_path(&dir,&version)?)?;
            f.write_all(text.as_bytes())?; f.sync_all()?;
            let meta=json!({"version":version,"base":base,"at":now,"author":author,"conflict":conflict && op=="file_write"});
            versions.push(meta.clone());
            if versions.len()>20 {versions.remove(0);}
            return Ok(meta)
        }
        "propose"=>{
            ensure!(s.proposals.len()<200, "calendar_limit");
            let title=field(c,"title",240)?;
            let start=field(c,"start",48)?;
            let end=field(c,"end",48)?;
            if start.len()==10 {
                ensure!(start.parse::<chrono::NaiveDate>()?<end.parse::<chrono::NaiveDate>()?);
            }else{ensure!(start.parse::<DateTime<Utc>>()?<end.parse::<DateTime<Utc>>()?);}
            let mut event = json!({"id":uid(),"title":title,"start":start,"end":end,"author":author});
            // Локальные события храним отдельно от недельного кэша Google.
            // Участник по MCP может только предложить событие.
            if user && c["local"] == true { event["local"] = json!(true); }
            s.proposals.push(event);
        }
        "accept_event" if user => {
            let event = s.proposals.iter_mut().find(|e| e["id"] == id).context("event_changed")?;
            event["local"] = json!(true);
        }
        "reject_event" if user => {
            // Отклонение из старого снимка не должно удалить уже принятую встречу.
            if let Some(index) = s.proposals.iter().position(|e| e["id"] == id) {
                ensure!((s.proposals[index]["local"] == true) == (c["local"] == true), "event_changed");
                s.proposals.remove(index);
            }
        }
        "timeout" if user=>{let minutes=c["minutes"].as_i64().context("minutes")?;ensure!((30..=10080).contains(&minutes));s.timeout=minutes;}
        "release" if user=>{
            let task=d.tasks.iter_mut().find(|t|t.id==id).context("task")?;
            ensure!(!s.chat_seq.contains_key(id));
            task.agent_id=None;task.status=Status::Queued;task.updated_at=now;
            s.active.remove(id);
        }
        "answer" if user=>{
            let text=field(c,"text",4000)?;
            let task=d.tasks.iter_mut().find(|t|t.id==id && t.status==Status::Waiting).context("task")?;
            let run=s.active.get(id).context("run")?;
            let record=s.runs.get_mut(run).context("run")?;
            record["answer"]=json!(text);record["revision"]=json!(revision);record["state"]=json!("started");
            task.updated_at=now;task.status=Status::Working;
        }
        "add_task"=>{
            ensure!(d.tasks.len()<MAX_TASKS);
            let (title,text)=task_text(c["title"].as_str().unwrap_or_default())?;
            let target=c["target"].as_str().filter(|v|!v.is_empty());
            let task=uid();
            if let Some(target)=target {
                ensure!(target.len()<=64 && target.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_'));
                if !user && !s.profiles.iter().any(|p|p.id==target){s.pending.insert(task.clone(),target.into());}
            }
            s.authors.insert(task.clone(),author.into());
            if let Some(text)=text{s.texts.insert(task.clone(),text);}
            d.tasks.push(Task{id:task.clone(),title,agent_id:target.map(str::to_owned),status:Status::Queued,updated_at:now,completed_at:None});
            return Ok(json!({"id":task}));
        }
        _=>bail!("unknown action")
    }
    Ok(Value::Null)
}

pub(super) fn prune_versions(root:&Path,before:&Shtab,after:&Shtab){
    if before.shared.files==after.shared.files{return;}
    let Ok(dir)=files(root) else{return};
    for (name,old) in &before.shared.files {
        for v in old {
            if after.shared.files.get(name).is_some_and(|new|new.contains(v)){continue;}
            if let Some(id)=v["version"].as_str() && let Ok(path)=version_path(&dir,id){
                let _=std::fs::remove_file(path);
            }
        }
    }
}

impl Hub {
    pub fn dispatch_desk(self:&std::sync::Arc<Self>,c:&Value)->anyhow::Result<Value>{
        let title=c["title"].as_str().unwrap_or_default();
        task_text(title)?;
        let targets=c["targets"].as_array().context("targets")?;
        let known=self.shtab();
        let mut unique=std::collections::HashSet::new();
        ensure!(!targets.is_empty());
        for v in targets{
            let id=v.as_str().context("target")?;
            ensure!(unique.insert(id) && known.agents.iter().any(|a|a.id==id && (a.room_id.is_some() || self.cloud_profile(id).is_some())));
        }
        let group=uid();
        let jobs=self.change_desk(|d|{
            let mut jobs=vec![];
            for target in targets{
                let id=shared_action(&self.data_dir,d,"add_task",&json!({"title":title,"target":target}),None)?["id"].as_str().unwrap().to_owned();
                d.shared.groups.insert(id.clone(),group.clone());
                if !d.shared.profiles.iter().any(|p|p.id==*target){jobs.push((id,target.as_str().unwrap().to_owned()));}
            }
            Ok(jobs)
        })?;
        for (task,room) in jobs {self.start_desk_chat(&task,&room)?;}
        Ok(json!({"group":group}))
    }

    pub fn start_desk_chat(self:&std::sync::Arc<Self>,task:&str,room:&str)->anyhow::Result<()>{
        self.room(room)?;
        let title=self.change_desk(|d|{
            let t=d.tasks.iter_mut().find(|v|v.id==task && v.status==Status::Queued).context("task")?;
            ensure!(!d.shared.chat_seq.contains_key(task));
            d.shared.pending.remove(task);
            t.agent_id=Some(room.into());t.status=Status::Working;t.updated_at=Utc::now();
            d.shared.chat_seq.insert(task.into(),u64::MAX);
            Ok(d.shared.texts.get(task).unwrap_or(&t.title).clone())
        })?;
        if let Err(error)=self.deliver_desk(room,&title,Default::default(),None,super::desk_turns::Source::Task(task)){
            self.change_desk(|d|{
                d.shared.chat_seq.remove(task);
                let t=d.tasks.iter_mut().find(|t|t.id==task).context("task")?;
                t.status=Status::Review;
                t.updated_at=Utc::now();
                d.shared.results.entry(task.into()).or_default().push(json!({
                    "text":crate::shtab::safe_line(&error.to_string(),300),"author":room,"at":t.updated_at,"error":true
                }));
                Ok(())
            })?;
        }
        Ok(())
    }
}

impl Hub {
    pub fn calendar_cache(&self,on:bool,week:Vec<Value>,posted:Option<String>)->anyhow::Result<()>{
        self.change_desk(|d|{
            d.shared.calendar_connected=on;
            // Google отдаёт только ближайшую неделю. Отправленная встреча остаётся в Штабе,
            // пока не появится там, иначе далёкая дата пропала бы из календаря.
            d.shared.proposals.retain(|v|{
                let sent=v["google"]==true || posted.as_ref().is_some_and(|id|v["id"]==*id);
                !sent || !week.iter().any(|e|e["id"]==v["id"])
            });
            for v in &mut d.shared.proposals{
                if posted.as_ref().is_some_and(|id|v["id"]==*id){v["local"]=json!(true);v["google"]=json!(true);}
                // После отключения встречу можно отправить снова, в том числе в другой аккаунт.
                if !on && let Some(event)=v.as_object_mut(){event.remove("google");}
            }
            d.shared.week=week;
            Ok(())
        })
    }
}

impl Hub{
    pub fn shtab_hooks_enabled(&self)->bool { self.shtab.lock().unwrap().shared.hooks }
    pub fn set_desk_hooks(&self,key:Option<String>)->anyhow::Result<()>{
        self.change_desk(|d|{d.hook=key.as_deref().map(crate::shtab::digest);d.shared.hooks=key.is_some();d.shared.external.clear();Ok(())})
    }
    pub fn desk_hook(&self,key:&str,v:Value)->anyhow::Result<()>{
        self.change_desk(|d|{
            ensure!(d.hook.as_ref()==Some(&crate::shtab::digest(key)) && key.len()==64);
            let event=field(&v,"event",30)?;
            let id=format!("ext-{}", &crate::shtab::digest(field(&v,"run",300)?)[..32]);
            let folder=field(&v,"folder",160)?;
            ensure!(!folder.contains(['/','\\']));
            let label=match field(&v,"kind",10)?{"codex"=>"Codex","claude"=>"Claude Code",_=>bail!("kind")};
            let active=matches!(event,"UserPromptSubmit"|"SubagentStart");
            let list=&mut d.shared.external;
            if list.get(&id).is_some_and(|r|r["active"]==false) {return Ok(());}
            let at=Utc::now();
            list.insert(id,json!({"name":format!("{label} · {folder}"),"active":active,"event":event,"at":at}));
            if list.len()>100 && let Some(key)=list.iter().min_by_key(|(_,v)|v["at"].as_str()).map(|(k,_)|k.clone()){list.remove(&key);}
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shtab_long_task_is_kept_whole() {
        let root=std::env::temp_dir();
        let add=|d:&mut Shtab,text:&str|shared_action(&root,d,"add_task",&json!({"title":text}),None).map(|v|v["id"].as_str().unwrap().to_owned());
        let mut d=Shtab::default();
        let long="я".repeat(15_000);
        let id=add(&mut d,&long).unwrap();
        assert_eq!(d.shared.texts[&id],long);
        assert_eq!(d.tasks[0].title,format!("{}…","я".repeat(120)));
        let id=add(&mut d,"  Собрать новости\r\n\r\nПодробности  ").unwrap();
        assert_eq!(d.tasks[1].title,"Собрать новости…");
        assert_eq!(d.shared.texts[&id],"Собрать новости\r\n\r\nПодробности");
        let id=add(&mut d,&"ж".repeat(300)).unwrap();
        assert!(!d.shared.texts.contains_key(&id));
        assert_eq!(d.tasks[2].title.chars().count(),300);
        assert_eq!(add(&mut d,&"я".repeat(TASK_CHARS+1)).unwrap_err().to_string(),"task_too_long");
        assert!(add(&mut d," \n ").is_err());
        assert_eq!((d.tasks.len(),d.shared.texts.len()),(3,2),"отклонённая задача следов не оставляет");
        let old=d.clone();
        d.tasks.remove(0);d.track_tasks(&old);
        assert_eq!(d.shared.texts.len(),1,"текст уходит вместе с задачей");
    }
    #[test]
    fn shtab_memory_and_versions() {
        let path=std::env::temp_dir().join(uid());std::fs::create_dir(&path).unwrap();
        let mut d=Shtab::default();
        for text in ["password=abc","sk-fake","пароль: 123"]{
            assert!(shared_action(&path,&mut d,"note",&json!({"text":text}),None).is_err());
        }
        shared_action(&path,&mut d,"note",&json!({"text":"test"}),Some("dot")).unwrap();
        assert_eq!(d.shared.memory[0]["accepted"],false);
        let id=d.shared.memory[0]["id"].clone();
        shared_action(&path,&mut d,"accept_note",&json!({"id":id}),None).unwrap();
        assert_eq!(d.shared.memory[0]["accepted"],true);
        shared_action(&path,&mut d,"undo_note",&json!({}),None).unwrap();
        assert_eq!(d.shared.memory[0]["accepted"],false);
        let write=|name:&str,text:&str|json!({"name":name,"text":text,"version":""});
        assert!(shared_action(&path,&mut d,"file_write",&write("../x","bad"),None).is_err());
        let a=shared_action(&path,&mut d,"file_write",&write("x","first"),None).unwrap();
        let b=shared_action(&path,&mut d,"file_write",&write("x","second"),Some("dot")).unwrap();
        assert_eq!(b["conflict"],true);
        assert_eq!(shared_action(&path,&mut d,"file_read",&json!({"name":"x","version":a["version"]}),None).unwrap()["text"],"first");
        for _ in 0..21 {
            let old=d.clone();
            shared_action(&path,&mut d,"file_write",&write("x","later"),None).unwrap();
            prune_versions(&path,&old,&d);
        }
        assert_eq!(files(&path).unwrap().read_dir().unwrap().count(),20);
        std::fs::remove_dir_all(&path).unwrap();
    }
}
