//! A local app-server owns authentication. Dynamic tools are answered by Chat::poll on the open Session.
use crate::{Call, Done, MAX_REPLY, MAX_ROUNDS, Msg, Reply, SYSTEM, Usage, clip, tools, user_parts};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{
    Arc, Weak,
    mpsc::{self, Receiver, Sender},
};
use std::time::{Duration, Instant};

type Answer = Result<Reply, String>;
type Wake = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct Turn {
    results: Sender<Done>,
    _alive: Arc<()>,
}
impl Turn {
    pub(crate) fn answer(&self, done: &[Done]) -> Result<(), String> {
        let [result] = done else { return Err("Codex: ожидался результат команды.".into()) };
        self.results.send(result.clone()).map_err(|_| "Codex завершил работу.".into())
    }
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(crate) fn start(model: &str, history: &[Msg], wake: Wake) -> Result<(Turn, Receiver<Answer>), String> {
    let Some((Msg::User(text, files), earlier)) = history.split_last() else {
        return Err("Нет сообщения для Codex.".into());
    };
    let prior = crate::chat::fold(earlier);
    let text = if prior.is_empty() { text.clone() } else { format!("Earlier conversation:\n{prior}\n\nCurrent request:\n{text}") };
    let input = user_parts(
        &text,
        files,
        |t| json!({"type":"text","text":t}),
        |mime, b64| json!({"type":"image","url":format!("data:{mime};base64,{b64}")}),
    );
    let (tx, replies) = mpsc::channel();
    let (results, rx) = mpsc::channel();
    let alive = Arc::new(());
    let weak = Arc::downgrade(&alive);
    let model = model.to_string();
    std::thread::Builder::new()
        .name("bimcraft-codex".into())
        .spawn(move || {
            let send = |r| {
                let _ = tx.send(r);
                wake();
            };
            let result = run(&model, input, &weak, rx, &send);
            send(result);
        })
        .map_err(|e| e.to_string())?;
    Ok((Turn { results, _alive: alive }, replies))
}

fn packet(out: &mut impl Write, value: Value) -> Result<(), String> {
    writeln!(out, "{value}").and_then(|()| out.flush()).map_err(|e| e.to_string())
}

fn run(model: &str, input: Vec<Value>, alive: &Weak<()>, answers: Receiver<Done>, send: &impl Fn(Answer)) -> Answer {
    let cwd = tempfile::tempdir().map_err(|e| e.to_string())?;
    let desktop_cli = std::path::Path::new("/usr/lib/chatgpt/resources/codex");
    let cli = if desktop_cli.is_file() { desktop_cli } else { std::path::Path::new("codex") };
    let mut server = Server(
        Command::new(cli)
            .args([
                "app-server",
                "--stdio",
                "-c",
                "mcp_servers={}",
                "-c",
                "web_search=\"disabled\"",
                "--disable",
                "apps",
                "--disable",
                "plugins",
                "--disable",
                "shell_tool",
                "--disable",
                "unified_exec",
                "--disable",
                "multi_agent",
            ])
            .env_remove("OPENAI_API_KEY")
            .env_remove("CODEX_API_KEY")
            .current_dir(cwd.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Не удалось запустить Codex CLI: {e}. Установите Codex и выполните codex login."))?,
    );
    let mut out = server.0.stdin.take().ok_or("Codex stdin")?;
    let mut reader = BufReader::new(server.0.stdout.take().ok_or("Codex stdout")?);
    let (lines, incoming) = mpsc::sync_channel(8);
    std::thread::Builder::new()
        .name("codex-stdio".into())
        .spawn(move || {
            loop {
                let mut line = String::new();
                match reader.by_ref().take(MAX_REPLY + 1).read_line(&mut line) {
                    Ok(n) if n > 0 && n as u64 <= MAX_REPLY => {
                        if lines.send(line).is_err() {
                            break;
                        }
                    }
                    _ => break,
                }
            }
        })
        .map_err(|e| e.to_string())?;
    packet(
        &mut out,
        json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"bimcraft","title":"BIMCraft","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}}}),
    )?;
    let mut text = String::new();
    let mut usage = Usage::default();
    let mut calls = 0;
    let deadline = Instant::now() + Duration::from_secs(600);
    while alive.strong_count() > 0 && Instant::now() < deadline {
        let line = match incoming.recv_timeout(Duration::from_millis(200)) {
            Ok(v) => v,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => return Err("Codex отключился. Проверьте codex login status и версию Codex CLI.".into()),
        };
        let event: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        if let Some(err) = event["error"]["message"].as_str() {
            return Err(format!("Codex: {}", clip(err, 500)));
        }
        let p = &event["params"];
        match event["method"].as_str() {
            Some("item/tool/call") => {
                calls += 1;
                if calls > MAX_ROUNDS {
                    return Err("Достигнут предел команд Codex за сообщение.".into());
                }
                let call = Call {
                    id: p["callId"].as_str().ok_or("Missing callId")?.into(),
                    name: p["tool"].as_str().ok_or("Missing tool")?.into(),
                    args: p["arguments"].clone(),
                };
                send(Ok(Reply {
                    text: std::mem::take(&mut text),
                    thinking: String::new(),
                    raw: Value::Null,
                    usage: Usage::default(),
                    calls: vec![call],
                }));
                let result =
                    answers.recv_timeout(deadline.saturating_duration_since(Instant::now())).map_err(|_| "Codex: запрос остановлен.")?;
                packet(
                    &mut out,
                    json!({"id":event["id"],"result":{"success":!result.error,"contentItems":[{"type":"inputText","text":result.text}]}}),
                )?;
            }
            Some("item/completed") if p["item"]["type"] == "agentMessage" => {
                if let Some(part) = p["item"]["text"].as_str() {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(part);
                    if text.len() as u64 > MAX_REPLY {
                        return Err("Слишком длинный ответ Codex.".into());
                    }
                }
            }
            Some("thread/tokenUsage/updated") => {
                let u = &p["tokenUsage"]["total"];
                usage = Usage { input: crate::count(&u["inputTokens"]), output: crate::count(&u["outputTokens"]) };
            }
            Some("turn/completed") => {
                if p["turn"]["status"] != "completed" {
                    return Err(format!("Codex: {}", clip(p["turn"]["error"]["message"].as_str().unwrap_or("Запрос прерван."), 500)));
                }
                return Ok(Reply { text, thinking: String::new(), calls: Vec::new(), raw: Value::Null, usage });
            }
            Some(_) if !event["id"].is_null() => {
                packet(&mut out, json!({"id":event["id"],"error":{"code":-32601,"message":"Only BIMCraft tools are available"}}))?
            }
            None if event["id"] == 1 => {
                packet(&mut out, json!({"method":"initialized"}))?;
                packet(&mut out, json!({"method":"account/read","id":2,"params":{"refreshToken":false}}))?;
            }
            None if event["id"] == 2 => {
                if event["result"]["account"]["type"] != "chatgpt" {
                    return Err("Войдите в Codex через ChatGPT командой codex login.".into());
                }
                packet(&mut out, json!({"id":5,"method":"config/read","params":{"includeLayers":false,"cwd":cwd.path()}}))?;
            }
            None if event["id"] == 5 => {
                // Codex merges empty tables with personal config. Disable each inherited MCP server for this thread only.
                let mut servers = serde_json::Map::new();
                if let Some(configured) = event["result"]["config"]["mcp_servers"].as_object() {
                    for name in configured.keys() {
                        servers.insert(name.clone(), json!({"enabled": false}));
                    }
                }
                let tools: Vec<_> = tools::all()
                    .into_iter()
                    .map(|t| json!({"type":"function","name":t.name,"description":t.about,"inputSchema":t.schema}))
                    .collect();
                packet(
                    &mut out,
                    json!({"id":3,"method":"thread/start","params":{"model":model,"modelProvider":"openai","allowProviderModelFallback":false,"cwd":cwd.path(),"environments":[],"selectedCapabilityRoots":[],"ephemeral":true,"approvalPolicy":"never","sandbox":"read-only","config":{"mcp_servers":servers},"baseInstructions":SYSTEM,"dynamicTools":tools}}),
                )?;
            }
            None if event["id"] == 3 => {
                let result = &event["result"];
                if result["model"] != model {
                    return Err(format!("Codex не предоставил выбранную модель {model}."));
                }
                packet(
                    &mut out,
                    json!({"id":4,"method":"turn/start","params":{"threadId":result["thread"]["id"],"input":input,"effort":"medium"}}),
                )?;
            }
            _ => {}
        }
    }
    Err("Codex: запрос остановлен или истекло время ожидания.".into())
}
