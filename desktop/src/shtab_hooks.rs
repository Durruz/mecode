use serde_json::{json,Value};
use std::{io::{Read,Write},path::PathBuf,sync::Arc};
use sha2::{Sha256,Digest};
use mecode_core::Hub;

fn payload(kind:&str,v:&Value)->Option<Value>{
    let event=v["hook_event_name"].as_str()?;
    if !events(kind).contains(&event){return None;}
    let folder=std::path::Path::new(v["cwd"].as_str()?).file_name()?.to_str()?;
    let turn=if kind=="codex"{"turn_id"}else{"prompt_id"};
    let run=format!("{}:{}:{}:{}",kind,v["session_id"].as_str()?,v[turn].as_str()?,v["agent_id"].as_str().unwrap_or(""));
    Some(json!({"event":event,"folder":folder,"run":run,"kind":kind,"at":chrono::Utc::now()}))
}
const PORT_FILE:&str="shtab-hook.port";
pub fn refresh_port(hub:&Hub,port:u16)->std::io::Result<()>{
    let mut tmp=tempfile::NamedTempFile::new_in(hub.data_dir())?;
    write!(tmp,"{port}")?;
    tmp.persist(hub.data_dir().join(PORT_FILE))?;
    Ok(())
}
/// Ключ хука. Приёмник в ядре и `forward_with` ждут ровно 64 шестнадцатеричных знака.
fn hook_key()->String{format!("{:x}",Sha256::digest(super::shtab_calendar::random()))}
pub fn forward(){
    if std::env::var_os("MECODE_MANAGED_TURN").is_some(){return;}
    let args:Vec<_>=std::env::args().skip(2).collect();
    forward_with(&args,std::io::stdin());
}
fn forward_with(args:&[String],input:impl Read){
    if args.len()!=3 || args[2].len()!=64 || !args[2].bytes().all(|c|c.is_ascii_hexdigit()){return;}
    let Ok(port)=std::fs::read_to_string(&args[1]).unwrap_or_default().trim().parse::<u16>() else{return;};
    let Ok(input)=serde_json::from_reader::<_,Value>(input.take(8*1024*1024)) else{return;};
    let Some(body)=payload(&args[0],&input).map(|p|p.to_string()) else{return;};
    let timeout=std::time::Duration::from_millis(400);
    if let Ok(mut s)=std::net::TcpStream::connect_timeout(&([127,0,0,1],port).into(),timeout){
        let _=s.set_write_timeout(Some(timeout));
        let _=write!(s,"POST /api/shtab/hook HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nX-Shtab-Hook: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",args[2],body.len());
    }
}
fn events(kind:&str)->Vec<&'static str>{
    let mut list=vec!["UserPromptSubmit","SubagentStart","SubagentStop","Stop","Interrupt"];
    if kind=="claude"{list.push("StopFailure");}
    list
}
fn patch(v:&mut Value,kind:&str,command:&str,enable:bool)->Option<()> {
    if v.get("hooks").is_none(){v.as_object_mut()?.insert("hooks".into(),json!({}));}
    let hooks=v["hooks"].as_object_mut()?;
    let own=command.rsplit_once(' ')?.0;
    for event in events(kind){
        let groups=hooks.entry(event).or_insert(json!([])).as_array_mut()?;
        groups.retain(|g|!g["hooks"].as_array().is_some_and(|a|a.len()==1 && a[0]["command"].as_str().is_some_and(|s|s.starts_with(&format!("{own} ")))));
        if enable{groups.push(json!({"hooks":[{"type":"command","command":command,"async":true,"timeout":2}]}));}
        if groups.is_empty(){hooks.remove(event);}
    }
    Some(())
}
fn path(kind:&str)->Option<PathBuf>{
    let (env,dir,file)=if kind=="codex"{("CODEX_HOME",".codex","hooks.json")}else{("CLAUDE_CONFIG_DIR",".claude","settings.json")};
    Some(std::env::var_os(env).map(PathBuf::from).or_else(||std::env::home_dir().map(|p|p.join(dir)))?.join(file))
}
#[tauri::command]
pub fn shtab_hooks(window:tauri::WebviewWindow,hub:tauri::State<'_,Arc<Hub>>,access:tauri::State<'_,crate::shtab::Access>,enable:bool,confirm:Option<String>)->Result<Value,String>{
    if !matches!(window.label(),"main"|"shtab"){return Err("window".into());}
    let exe=std::env::current_exe().map_err(|_|"path")?;
    let exe=exe.to_str().ok_or("exe")?;
    if exe.contains(['"','\u{60}','$','%','\n','\r']){return Err("path".into())}
    let port=tauri::Url::parse(&access.api).map_err(|_|"address")?.port().ok_or("port")?;
    let endpoint=hub.data_dir().join(PORT_FILE);
    let endpoint=endpoint.to_str().ok_or("path")?;
    if endpoint.contains(['"','\u{60}','$','%','\n','\r']) {return Err("path".into())}
    let key=hook_key();
    let mut changes=vec![];
    let mut digest=Sha256::new();
    digest.update([enable as u8]);
    let mut previews=vec![];
    for kind in ["codex","claude"]{
        let file=path(kind).ok_or("path")?;
        let original=match std::fs::read_to_string(&file){Ok(v)=>v,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>"{}".into(),_=>return Err("settings".into())};
        let mut v:Value=serde_json::from_str(&original).map_err(|_|"json")?;
        let command=format!("\"{exe}\" --shtab-hook {kind} \"{endpoint}\" ");
        digest.update(file.to_string_lossy().as_bytes());digest.update(original.as_bytes());digest.update(command.as_bytes());
        patch(&mut v,kind,&format!("{command}{key}"),enable).ok_or("hooks")?;
        previews.push(json!({"file":file,"events":events(kind),"command":format!("{command}…")}));
        if enable || original!="{}"{let exists=file.exists();changes.push((file,v,exists.then_some(original)));}
    }
    let stamp=format!("{:x}",digest.finalize());
    if confirm.is_none(){return Ok(json!({"stamp":stamp,"changes":previews}))}
    if confirm!=Some(stamp){return Err("changed".into());}
    if enable {refresh_port(&hub,port).map_err(|_|"port")?;}
    let mut staged=vec![];
    for (file,v,old) in &changes {
        let parent=file.parent().ok_or("path")?;
        std::fs::create_dir_all(parent).map_err(|_|"directory")?;
        let mut tmp=tempfile::NamedTempFile::new_in(parent).map_err(|_|"tmp")?;
        serde_json::to_writer_pretty(&mut tmp,v).map_err(|_|"json")?;
        if std::fs::read_to_string(file).ok().as_ref()!=old.as_ref() {return Err("changed".into());}
        staged.push((file,tmp,old));
    }
    let mut applied=vec![];
    let result=(||->Result<(),String>{
        for (file,tmp,old) in staged {
            tmp.persist(file).map_err(|_|"save")?;
            applied.push((file,old));
        }
        hub.set_desk_hooks(enable.then_some(key)).map_err(|_|"save".to_string())
    })();
    if let Err(e)=result {
        for (file,old) in applied.into_iter().rev() {
            if let Some(content)=old {std::fs::write(file,content).map_err(|_|"rollback")?;}
            else {std::fs::remove_file(file).map_err(|_|"rollback")?;}
        }
        return Err(e);
    }
    Ok(Value::Null)
}
#[cfg(test)]
mod tests{
    use super::*;
    /// Один запрос хука: заголовки и тело. `None` — за отведённое время никто не пришёл.
    fn receive(listener:&std::net::TcpListener,wait:u64)->Option<(String,String)>{
        listener.set_nonblocking(true).unwrap();
        let until=std::time::Instant::now()+std::time::Duration::from_millis(wait);
        let mut socket=loop{
            if let Ok((s,_))=listener.accept(){break s}
            if std::time::Instant::now()>until{return None}
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        socket.set_nonblocking(false).unwrap();
        socket.set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
        let mut text=String::new();
        socket.read_to_string(&mut text).unwrap();
        text.split_once("\r\n\r\n").map(|(a,b)|(a.into(),b.into()))
    }
    #[test]
    fn shtab_hook_key_fits_the_receiver_and_survives_a_new_port(){
        let dir=tempfile::tempdir().unwrap();
        let hub=Hub::new(mecode_core::Config::default(),dir.path()).unwrap();
        let endpoint=dir.path().join(PORT_FILE).to_str().unwrap().to_owned();
        let event=json!({"hook_event_name":"Stop","session_id":"s","turn_id":"t","cwd":"C:/x/folder","prompt":"секрет"}).to_string();
        let key=hook_key();
        assert_ne!(key,hook_key());
        hub.set_desk_hooks(Some(key.clone())).unwrap();
        // Второй проход — Mecode перезапустили: порт другой, команда в настройках агента та же.
        for _ in 0..2{
            let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            refresh_port(&hub,listener.local_addr().unwrap().port()).unwrap();
            forward_with(&["codex".into(),endpoint.clone(),key.clone()],event.as_bytes());
            let (head,body)=receive(&listener,3000).expect("событие не дошло");
            assert!(head.starts_with("POST /api/shtab/hook HTTP/1.1\r\n"),"{head}");
            assert!(head.contains(&format!("X-Shtab-Hook: {key}")) && head.contains(&format!("Content-Length: {}",body.len())));
            assert!(!body.contains("секрет"));
            hub.desk_hook(&key,serde_json::from_str(&body).unwrap()).unwrap();
            assert!(hub.desk_hook(&hook_key(),serde_json::from_str(&body).unwrap()).is_err(),"чужой ключ принят");
        }
        assert_eq!(hub.shtab().shared.external.len(),1);
        let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        refresh_port(&hub,listener.local_addr().unwrap().port()).unwrap();
        for bad in ["short".to_owned(),"я".repeat(32),"g".repeat(64)]{forward_with(&["codex".into(),endpoint.clone(),bad],event.as_bytes());}
        forward_with(&["codex".into(),endpoint+".нет",key],event.as_bytes());
        assert!(receive(&listener,300).is_none(),"отправлено без верного ключа или порта");
    }
    #[test]
    fn shtab_hook_only_forwards_metadata_and_preserves_others(){
        let mut v=json!({"hooks":{"Stop":[{"hooks":[{"command":"third party"}]}]},"keep":true});
        let old=v.clone();
        let cmd="app --shtab-hook codex 1234 fake";
        patch(&mut v,"codex",cmd,true).unwrap();
        patch(&mut v,"codex",cmd,false).unwrap();
        assert_eq!(v,old);
        let p=payload("codex",&json!({"hook_event_name":"Stop","session_id":"x","turn_id":"t","cwd":"/private/folder","prompt":"sensitive","transcript_path":"private"})).unwrap();
        assert!(!p.to_string().contains("private")&&!p.to_string().contains("sensitive"));
    }
}