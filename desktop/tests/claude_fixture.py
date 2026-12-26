"""Ввод имитации Claude Code на Rust для сценариев окна.

Настоящий CLI работает двумя способами: отдельный запуск читает весь ввод как одно сообщение,
открытый процесс (`--input-format stream-json`) получает сообщения и служебные запросы строками JSON.
"""

INPUT = r'''
#[allow(dead_code)]
enum Ask{Turn(String),Catalog(String),Context(String)}
/// Строковое поле JSON без разбора всего сообщения.
fn field(line:&str,name:&str)->String{
    let key=format!("\"{name}\":\"");
    let Some(start)=line.find(&key).map(|i|i+key.len()) else {return String::new()};
    let (mut out,mut chars)=(String::new(),line[start..].chars());
    while let Some(c)=chars.next(){
        match c{
            '"'=>break,
            '\\'=>match chars.next(){Some('n')=>out.push('\n'),Some('t')=>out.push('\t'),Some('r')=>{},Some(c)=>out.push(c),None=>{}},
            c=>out.push(c),
        }
    }
    out
}
fn asks()->Box<dyn Iterator<Item=Ask>>{
    if !std::env::args().any(|a|a=="--input-format") {
        return Box::new(std::iter::once_with(||Ask::Turn(std::io::read_to_string(std::io::stdin()).unwrap())));
    }
    Box::new(std::io::stdin().lines().map_while(Result::ok).filter_map(|line|{
        if line.contains("\"control_request\"") {
            let id=field(&line,"request_id");
            return match field(&line,"subtype").as_str(){"initialize"=>Some(Ask::Catalog(id)),"get_context_usage"=>Some(Ask::Context(id)),_=>None};
        }
        line.contains("\"type\":\"user\"").then(||Ask::Turn(field(&line,"content")))
    }))
}
'''
