//! Google is authoritative. Only the current week's display data goes into the HQ snapshot.
use std::sync::Arc;
use mecode_core::{Hub,secrets};
use base64::{Engine,engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime,Utc,Local,Duration,TimeZone};
use sha2::{Sha256,Digest};
use serde_json::{json,Value};
use tauri::Url;
use tokio::io::{AsyncReadExt,AsyncWriteExt};

const EVENTS:&str="https://www.googleapis.com/calendar/v3/calendars/primary/events";
const TOKEN:&str="https://oauth2.googleapis.com/token";
const STORE:&str="shtab-google";
/// Адреса Google. В тестах вместо них местный сервер.
struct Google{events:String,token:String}
impl Default for Google{fn default()->Self{Self{events:EVENTS.into(),token:TOKEN.into()}}}
static LOCK:tokio::sync::Mutex<()>=tokio::sync::Mutex::const_new(());
type Result<T>=std::result::Result<T,String>;

pub(super) fn random()->String{
    let mut h=Sha256::new();
    for _ in 0..3{ h.update(uuid::Uuid::new_v4().as_bytes()); }
    URL_SAFE_NO_PAD.encode(h.finalize())
}
fn encode(data:&[(&str,&str)])->String{
    let mut url=Url::parse(TOKEN).unwrap();
    url.query_pairs_mut().extend_pairs(data);
    url.query().unwrap().into()
}
fn status(code:u16)->Result<()> {
    match code {200..=299=>Ok(()),401|403=>Err("auth".into()),410=>Err("reset".into()),_=>Err("network".into())}
}
async fn grant(http:&reqwest::Client,token:&str,params:&[(&str,&str)])->Result<Value>{
    let res=http.post(token).header("Content-Type","application/x-www-form-urlencoded").body(encode(params)).send().await.map_err(|_|"network")?;
    // Сбой у Google или лимит запросов не значит, что доступ отозван: входить заново не нужно.
    match res.status().as_u16(){200..=299=>{},429|500..=599=>return Err("network".into()),_=>return Err("auth".into())}
    res.json().await.map_err(|_|"auth".into())
}
pub(super) async fn authorize_scoped(http:&reqwest::Client,token:&str,client:&str,secret:&str,scope:&str)->Result<Value>{
    if client.is_empty() || secret.is_empty(){return Err("auth".into())}
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(|_|"network")?;
    let redirect=format!("http://{}/",listener.local_addr().map_err(|_|"network")?);
    let verifier=random();let state=random();
    let challenge=URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut auth=Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap();
    auth.query_pairs_mut().extend_pairs([("client_id",client),("redirect_uri",&redirect),("response_type","code"),("scope",scope),("access_type","offline"),("prompt","consent"),("code_challenge",&challenge),("code_challenge_method","S256"),("state",&state)]);
    crate::settings::settings_open_url(auth.as_str()).map_err(|_|"auth")?;
    let wait=async {
        loop {
            let (mut socket,_)=listener.accept().await.map_err(|_|"auth".to_owned())?;
            let mut input=vec![0;8192];
            let mut used=0;
            while used<input.len() && !input[..used].contains(&b'\n'){
                let n=socket.read(&mut input[used..]).await.map_err(|_|"auth".to_owned())?;
                if n==0{break} used+=n;
            }
            let line=String::from_utf8_lossy(&input[..used]);
            let Some(path)=line.strip_prefix("GET ").and_then(|v|v.split_whitespace().next()).filter(|p|p.starts_with("/?")) else{continue};
            let Ok(url)=Url::parse(&redirect).unwrap().join(path) else{continue};
            if !url.query_pairs().any(|(k,v)|k=="state" && v==state){continue;}
            let _=socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n").await;
            return url.query_pairs().find(|(k,_)|k=="code").map(|(_,v)|v.into_owned()).ok_or("auth".to_owned());
        }
    };
    let code=tokio::time::timeout(std::time::Duration::from_secs(180),wait).await.map_err(|_|"auth")??;
    let data=grant(http,token,&[("client_id",client),("client_secret",secret),("code",&code),("code_verifier",&verifier),("redirect_uri",&redirect),("grant_type","authorization_code")]).await?;
    if let Some(granted) = data["scope"].as_str() {
        if !scope.split_whitespace().all(|needed| granted.split_whitespace().any(|item| item == needed)) { return Err("auth".into()); }
    }
    Ok(json!({"client":client,"secret":secret,"refresh":data["refresh_token"].as_str().ok_or("auth")?}))
}

fn event_body(v:&Value)->Value{
    let date=if v["start"].as_str().is_some_and(|s|s.len()==10){"date"}else{"dateTime"};
    json!({"id":v["id"],"summary":v["title"],"start":{(date):v["start"]},"end":{(date):v["end"]}})
}
fn merge(events:&mut Vec<Value>,items:&[Value],from:DateTime<Utc>,until:DateTime<Utc>){
    for item in items{
        events.retain(|v|v["id"]!=item["id"]);
        if item["status"]=="cancelled"{continue;}
        let get=|key:&str|item[key]["dateTime"].as_str().or(item[key]["date"].as_str()).unwrap_or_default();
        let start=get("start");let end=get("end");
        let inside=if start.len()==10{
            end>from.with_timezone(&Local).date_naive().to_string().as_str() && start<until.with_timezone(&Local).date_naive().to_string().as_str()
        }else{
            start.parse::<DateTime<Utc>>().is_ok_and(|t|t<until) && end.parse::<DateTime<Utc>>().is_ok_and(|t|t>from)
        };
        if inside{ events.push(json!({"id":item["id"],"title":item["summary"],"start":start,"end":end}));}
    }
}
#[tauri::command]
pub async fn shtab_calendar(window:tauri::WebviewWindow,hub:tauri::State<'_,Arc<Hub>>,op:String,client:Option<String>,secret:Option<String>,id:Option<String>)->Result<()>{
    if !matches!(window.label(),"main"|"shtab"){return Err("auth".into())}
    let _guard=LOCK.lock().await;
    let dir=hub.data_dir();
    if op=="disconnect" {
        secrets::forget(STORE,dir);
        return hub.calendar_cache(false,vec![],None).map_err(|_|"storage".into())
    }
    let http=reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(std::time::Duration::from_secs(30)).build().map_err(|_|"network")?;
    let google=Google::default();
    let mut cred:Value=if op=="connect" {
        let v=authorize_scoped(&http,&google.token,client.as_deref().unwrap_or_default(),secret.as_deref().unwrap_or_default(),"https://www.googleapis.com/auth/calendar.events").await?;
        secrets::save(STORE,dir,&v.to_string()).map_err(|_|"storage")?;
        hub.calendar_cache(true,vec![],None).map_err(|_|"storage")?;
        v
    }else{
        serde_json::from_str(&secrets::load(STORE,dir).ok_or("auth")?).map_err(|_|"auth")?
    };
    exchange(&http,&google,&hub,&mut cred,&op,id).await?;
    secrets::save(STORE,dir,&cred.to_string()).map_err(|_|"storage".into())
}
/// Весь обмен с Google после входа. Ключи не сохраняет: `cred` записывает команда.
async fn exchange(http:&reqwest::Client,google:&Google,hub:&Hub,cred:&mut Value,op:&str,id:Option<String>)->Result<()>{
    let token=grant(http,&google.token,&[("grant_type","refresh_token"),("client_id",cred["client"].as_str().ok_or("auth")?),("client_secret",cred["secret"].as_str().ok_or("auth")?),("refresh_token",cred["refresh"].as_str().ok_or("auth")?)]).await?;
    let access=token["access_token"].as_str().ok_or("auth")?;
    let shared=hub.shtab().shared;
    let mut posted=None;
    if op=="put" {
        let id=id.ok_or("event")?;
        let Some(event)=shared.proposals.iter().find(|v|v["id"]==id && v["google"]!=true) else{return Ok(())};
        let res=http.post(&google.events).bearer_auth(access).json(&event_body(event)).send().await.map_err(|_|"network")?;
        if res.status().as_u16()!=409{status(res.status().as_u16())?;}
        posted=Some(id);
    }
    let today=Local::now().date_naive();
    let midnight=|d:chrono::NaiveDate|Local.from_local_datetime(&d.and_hms_opt(0,0,0).unwrap()).earliest().map(|t|t.with_timezone(&Utc)).ok_or("time");
    let start=midnight(today)?;let end=midnight(today+Duration::days(7))?;
    let mut sync=cred["sync"].as_str().filter(|_|cred["day"]==today.to_string()).map(str::to_string);
    let mut events=shared.week;
    let mut page=None::<String>;
    let mut reset=false;
    loop {
        if sync.is_none() && page.is_none(){events.clear();}
        let mut url=Url::parse(&google.events).map_err(|_|"network")?;
        url.query_pairs_mut().append_pair("singleEvents","true").append_pair("showDeleted","true").append_pair("maxResults","2500");
        if let Some(t)=&sync {url.query_pairs_mut().append_pair("syncToken",t);}
        else {url.query_pairs_mut().append_pair("timeMin",&start.to_rfc3339()).append_pair("timeMax",&end.to_rfc3339());}
        if let Some(p)=&page{url.query_pairs_mut().append_pair("pageToken",p);}
        let res=http.get(url).bearer_auth(access).send().await.map_err(|_|"network")?;
        if res.status().as_u16()==410 && !reset {reset=true;sync=None;page=None;continue}
        status(res.status().as_u16())?;
        let body=res.json::<Value>().await.map_err(|_|"network")?;
        merge(&mut events,body["items"].as_array().ok_or("network")?,start,end);
        page=body["nextPageToken"].as_str().map(str::to_string);
        if page.is_none(){cred["sync"]=body["nextSyncToken"].clone();break;}
    }
    events.sort_by_key(|v|v["start"].as_str().unwrap_or_default().to_owned());
    hub.calendar_cache(true,events,posted).map_err(|_|"storage")?;
    cred["day"]=json!(today.to_string());
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::sync::Mutex;
    type Log=Arc<Mutex<Vec<(String,String)>>>;
    /// Местный Google: отвечает заготовками по очереди и запоминает первую строку и тело запроса.
    async fn fake(answers:Vec<(u16,Value)>)->(Google,Log){
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address=format!("http://{}",listener.local_addr().unwrap());
        let log=Log::default();let seen=log.clone();
        tokio::spawn(async move{
            for (code,answer) in answers{
                let Ok((mut socket,_))=listener.accept().await else{return};
                let mut input=vec![];let mut part=[0;4096];
                let (head,body)=loop{
                    let n=socket.read(&mut part).await.unwrap_or(0);input.extend_from_slice(&part[..n]);
                    let text=String::from_utf8_lossy(&input).into_owned();
                    if let Some((head,body))=text.split_once("\r\n\r\n"){
                        let size=head.lines().find_map(|l|l.to_ascii_lowercase().strip_prefix("content-length:").map(|v|v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                        if body.len()>=size{break (head.to_owned(),body.to_owned())}
                    }
                    if n==0{return}
                };
                seen.lock().unwrap().push((head.lines().next().unwrap().to_owned(),body));
                let answer=answer.to_string();
                let _=socket.write_all(format!("HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",answer.len()).as_bytes()).await;
            }
        });
        (Google{events:format!("{address}/events"),token:format!("{address}/token")},log)
    }
    struct Bench{_dir:tempfile::TempDir,hub:Arc<Hub>,http:reqwest::Client,cred:Value}
    impl Bench{
        fn new()->Self{
            let dir=tempfile::tempdir().unwrap();
            let hub=Hub::new(mecode_core::Config::default(),dir.path()).unwrap();
            hub.calendar_cache(true,vec![json!({"id":"old","title":"Прежнее","start":day(1),"end":day(2)})],None).unwrap();
            let http=reqwest::Client::builder().no_proxy().timeout(std::time::Duration::from_secs(5)).build().unwrap();
            Self{_dir:dir,hub,http,cred:json!({"client":"c","secret":"s","refresh":"r"})}
        }
        async fn run(&mut self,google:&Google,op:&str,id:Option<String>)->Result<()>{exchange(&self.http,google,&self.hub,&mut self.cred,op,id).await}
        fn propose(&self,start:&str,end:&str)->String{
            self.hub.desk_action(json!({"op":"propose","title":"Созвон","start":start,"end":end})).unwrap();
            self.hub.shtab().shared.proposals.last().unwrap()["id"].as_str().unwrap().to_owned()
        }
        fn week(&self)->Vec<String>{self.hub.shtab().shared.week.iter().map(|v|v["id"].as_str().unwrap().to_owned()).collect()}
    }
    fn day(n:i64)->String{(Local::now().date_naive()+Duration::days(n)).to_string()}
    fn key()->(u16,Value){(200,json!({"access_token":"a"}))}
    fn event(id:&str,n:i64)->Value{json!({"id":id,"summary":id,"start":{"date":day(n)},"end":{"date":day(n+1)}})}
    fn posts(log:&Log)->usize{log.lock().unwrap().iter().filter(|(line,_)|line.starts_with("POST /events")).count()}

    #[tokio::test]
    async fn shtab_calendar_rereads_the_week_after_410(){
        let mut b=Bench::new();
        b.cred["sync"]=json!("stale");b.cred["day"]=json!(day(0));
        let (google,log)=fake(vec![key(),(410,json!({})),(200,json!({"items":[event("one",1)],"nextPageToken":"p2"})),(200,json!({"items":[event("two",2)],"nextSyncToken":"fresh"}))]).await;
        b.run(&google,"sync",None).await.unwrap();
        assert_eq!(b.week(),["one","two"]);
        assert_eq!((&b.cred["sync"],&b.cred["day"]),(&json!("fresh"),&json!(day(0))));
        let log=log.lock().unwrap();
        assert!(log[1].0.contains("syncToken=stale") && !log[1].0.contains("timeMin"));
        assert!(log[2].0.contains("timeMin=") && !log[2].0.contains("syncToken"));
        assert!(log[3].0.contains("pageToken=p2"));
    }
    #[tokio::test]
    async fn shtab_calendar_tells_revoked_access_from_a_failure(){
        for (code,word) in [(400,"auth"),(401,"auth"),(429,"network"),(503,"network")]{
            let mut b=Bench::new();let id=b.propose("2027-02-01","2027-02-02");
            let (google,log)=fake(vec![(code,json!({"error":"invalid_grant"}))]).await;
            assert_eq!(b.run(&google,"put",Some(id)).await,Err(word.into()),"{code}");
            assert_eq!((b.week(),b.hub.shtab().shared.proposals.len(),posts(&log)),(vec!["old".to_owned()],1,0));
        }
        let mut b=Bench::new();b.propose("2027-02-01","2027-02-02");
        let closed=std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let google=Google{events:format!("http://{closed}/events"),token:format!("http://{closed}/token")};
        assert_eq!(b.run(&google,"sync",None).await,Err("network".into()));
        assert_eq!((b.week(),b.hub.shtab().shared.proposals.len()),(vec!["old".to_owned()],1));
    }
    #[tokio::test]
    async fn shtab_calendar_puts_an_event_once(){
        // 409: прошлое нажатие дошло до Google, а ответ потерялся.
        for code in [200,409]{
            let mut b=Bench::new();
            let id=b.propose("2027-02-01","2027-02-02");
            let (google,log)=fake(vec![key(),(code,json!({})),(200,json!({"items":[],"nextSyncToken":"n"})),key()]).await;
            b.run(&google,"put",Some(id.clone())).await.unwrap();
            let kept=b.hub.shtab().shared.proposals;
            assert_eq!((kept.len(),&kept[0]["local"],&kept[0]["google"]),(1,&json!(true),&json!(true)),"далёкая дата не пропадает из Штаба");
            b.run(&google,"put",Some(id.clone())).await.unwrap();
            assert_eq!(posts(&log),1);
            let sent:Value=serde_json::from_str(&log.lock().unwrap()[1].1).unwrap();
            assert_eq!(sent,json!({"id":id,"summary":"Созвон","start":{"date":"2027-02-01"},"end":{"date":"2027-02-02"}}));
        }
    }
    #[tokio::test]
    async fn shtab_calendar_hands_a_sent_event_over_to_google(){
        let mut b=Bench::new();
        let id=b.propose(&day(20),&day(21));
        let other=b.propose(&day(22),&day(23));
        let (google,_)=fake(vec![key(),(200,json!({})),(200,json!({"items":[],"nextSyncToken":"n"})),key(),(200,json!({"items":[event(&id,6)],"nextSyncToken":"n2"}))]).await;
        b.run(&google,"put",Some(id.clone())).await.unwrap();
        assert_eq!(b.hub.shtab().shared.proposals.len(),2);
        b.run(&google,"sync",None).await.unwrap();
        // Дальше дату и название ведёт Google, второй записи быть не должно.
        assert_eq!(b.week(),[id]);
        let left=b.hub.shtab().shared.proposals;
        assert_eq!((left.len(),&left[0]["id"]),(1,&json!(other)));
        b.hub.calendar_cache(true,vec![],Some(other)).unwrap();
        b.hub.calendar_cache(false,vec![],None).unwrap();
        let left=b.hub.shtab().shared.proposals;
        assert!(left[0]["local"]==true && left[0]["google"].is_null(),"без Google встреча остаётся своей");
    }
    #[tokio::test]
    async fn shtab_calendar_keeps_time_zones(){
        let mut b=Bench::new();
        let id=b.propose("2027-02-01T09:00:00Z","2027-02-01T10:00:00Z");
        let noon=Local.from_local_datetime(&(Local::now().date_naive()+Duration::days(1)).and_hms_opt(12,0,0).unwrap()).unwrap();
        let far=noon.with_timezone(&chrono::FixedOffset::east_opt(5*3600).unwrap());
        let past=far-Duration::days(3);
        let item=|id:&str,t:DateTime<chrono::FixedOffset>|json!({"id":id,"start":{"dateTime":t.to_rfc3339()},"end":{"dateTime":(t+Duration::hours(1)).to_rfc3339()}});
        let (google,log)=fake(vec![key(),(200,json!({})),(200,json!({"items":[item("in",far),item("past",past)],"nextSyncToken":"n"}))]).await;
        b.run(&google,"put",Some(id)).await.unwrap();
        assert_eq!(b.week(),["in"]);
        let sent:Value=serde_json::from_str(&log.lock().unwrap()[1].1).unwrap();
        assert_eq!(sent["start"],json!({"dateTime":"2027-02-01T09:00:00Z"}));
    }
    #[test]
    fn all_day_zones_and_duplicate_changes(){
        let mut week=vec![];
        let day=json!({"id":"abc","start":"2026-07-04","end":"2026-07-05","title":"A"});
        let items=[event_body(&day),json!({"id":"def","start":{"dateTime":"2026-07-06T01:00:00+05:00"},"end":{"dateTime":"2026-07-06T02:00:00+05:00"}})];
        for _ in 0..2{merge(&mut week,&items,"2026-07-02T00:00:00Z".parse().unwrap(),"2026-07-06T00:00:00Z".parse().unwrap());}
        assert_eq!(week.len(),2);assert_eq!(week[0]["start"],"2026-07-04");
        assert_eq!(status(410),Err("reset".into()));assert_eq!(status(401),Err("auth".into()));assert_eq!(status(503),Err("network".into()));
    }
}
