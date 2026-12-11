use crate::Fallible;
use crate::environment::Environment;
use crate::plugin::{Entrypoint, Options, Prompter};
use crate::session::{Launched, Outcome, Refused, Session};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{self, BufRead as _, Read as _, Write as _};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

const PROTOCOL: u64 = 1;

/// What the host waits on: lines from the client, and while a program
/// is attached, what it writes to its terminal.
enum Event {
    Line(String),
    Hangup,
    Output(String),
    Detached,
}

/// One JSON-RPC message from the client, sorted by shape.
enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    Response {
        id: Value,
        outcome: Result<Value, RpcError>,
    },
    Invalid(RpcError),
}

#[derive(Deserialize)]
struct RpcError {
    code: i64,
    message: String,
}

#[derive(Deserialize)]
struct PluginParams {
    plugin: String,
}

#[derive(Deserialize)]
struct LaunchParams {
    plugin: String,
    #[serde(flatten)]
    entrypoint: Entrypoint,
}

#[derive(Deserialize)]
struct InitializeParams {
    protocol: u64,
}

#[derive(Deserialize)]
struct TerminalSize {
    rows: u16,
    cols: u16,
}

impl RpcError {
    fn new(code: i64, message: impl ToString) -> RpcError {
        RpcError {
            code,
            message: message.to_string(),
        }
    }

    fn refused(refused: Refused) -> RpcError {
        let code = match refused {
            Refused::NoPlugin(_) => -32000,
            Refused::Unavailable(_) => -32001,
            Refused::NoCommand(_) => -32602,
        };
        RpcError::new(code, refused)
    }

    fn internal(error: Box<dyn std::error::Error>) -> RpcError {
        match error.downcast::<Refused>() {
            Ok(refused) => RpcError::refused(*refused),
            Err(error) => RpcError::new(-32603, error),
        }
    }

    fn json(&self) -> Value {
        json!({"code": self.code, "message": self.message})
    }
}

impl Incoming {
    fn parse(line: &str) -> Incoming {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return Incoming::Invalid(RpcError::new(-32700, "parse error"));
        };
        let id = message.get("id").cloned();
        let method = message.get("method").and_then(Value::as_str);
        let params = message.get("params").cloned().unwrap_or(json!({}));
        match (id, method) {
            (Some(id), Some(method)) => Incoming::Request {
                id,
                method: method.into(),
                params,
            },
            (None, Some(method)) => Incoming::Notification {
                method: method.into(),
                params,
            },
            (Some(id), None) => Incoming::Response {
                id,
                outcome: match message.get("error") {
                    Some(error) => Err(serde_json::from_value(error.clone())
                        .unwrap_or(RpcError::new(-32603, error))),
                    None => {
                        Ok(message.get("result").cloned().unwrap_or_default())
                    }
                },
            },
            (None, None) => {
                Incoming::Invalid(RpcError::new(-32600, "invalid request"))
            }
        }
    }
}

/// The far end of `gnosis rpc`: where host requests and responses go,
/// and the one stream every client message and terminal byte arrives on.
struct Client {
    events: Receiver<Event>,
    sender: Sender<Event>,
    next_id: u64,
    hung_up: bool,
}

pub fn serve(environment: &Environment) -> Fallible<()> {
    let (sender, events) = mpsc::channel();
    let lines = sender.clone();
    thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            if lines.send(Event::Line(line)).is_err() {
                return;
            }
        }
        _ = lines.send(Event::Hangup);
    });
    let mut client = Client {
        events,
        sender,
        next_id: 0,
        hung_up: false,
    };
    let mut session = None;
    while let Some(incoming) = client.next_incoming() {
        match incoming {
            Incoming::Request { id, method, params } => {
                let outcome = dispatch(
                    environment,
                    &mut session,
                    &mut client,
                    &method,
                    params,
                );
                client.respond(id, outcome)?;
            }
            Incoming::Invalid(error) => {
                client.respond(Value::Null, Err(error))?
            }
            Incoming::Notification { .. } | Incoming::Response { .. } => {}
        }
    }
    Ok(())
}

fn dispatch(
    environment: &Environment,
    session: &mut Option<Session>,
    client: &mut Client,
    method: &str,
    params: Value,
) -> Result<Value, RpcError> {
    if method == "initialize" {
        let params: InitializeParams = parse(params)?;
        if params.protocol != PROTOCOL {
            return Err(RpcError::new(
                -32602,
                format!("this host speaks protocol {PROTOCOL}"),
            ));
        }
        *session = Some(load(environment)?);
        return Ok(state(session));
    }
    let Some(loaded) = session.as_mut() else {
        return Err(RpcError::new(-32003, "send initialize first"));
    };
    match method {
        "start" => loaded.start(client),
        "state" => {}
        "launch" => {
            let params: LaunchParams = parse(params)?;
            let launched = loaded
                .launch(&params.plugin, params.entrypoint, client)
                .map_err(RpcError::refused)?;
            return Ok(launch_result(launched, loaded));
        }
        "enable" | "disable" => {
            let params: PluginParams = parse(params)?;
            loaded
                .set_enabled(&params.plugin, method == "enable")
                .map_err(RpcError::internal)?;
            *session = Some(load(environment)?);
        }
        "settings" => {
            let params: PluginParams = parse(params)?;
            loaded
                .settings(&params.plugin, client)
                .map_err(RpcError::internal)?;
            *session = Some(load(environment)?);
        }
        "config" => {
            loaded.config(client).map_err(RpcError::internal)?;
            *session = Some(load(environment)?);
        }
        "reload" => *session = Some(load(environment)?),
        _ => return Err(RpcError::new(-32601, format!("no method {method}"))),
    }
    Ok(state(session))
}

fn load(environment: &Environment) -> Result<Session, RpcError> {
    Session::load(environment).map_err(|error| RpcError::new(-32003, error))
}

fn state(session: &Option<Session>) -> Value {
    json!(session.as_ref().map(Session::state))
}

fn launch_result(launched: Launched, session: &Session) -> Value {
    let (outcome, error) = match launched.outcome {
        Outcome::Ok => ("ok", None),
        Outcome::Cancelled => ("cancelled", None),
        Outcome::Failed(error) => ("failed", Some(error)),
    };
    let mut result = json!({
        "outcome": outcome,
        "output": launched.output,
        "state": session.state(),
    });
    if let Some(error) = error {
        result["error"] = json!(error);
    }
    result
}

fn parse<T: for<'de> Deserialize<'de>>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params).map_err(|error| RpcError::new(-32602, error))
}

impl Client {
    fn next_incoming(&mut self) -> Option<Incoming> {
        loop {
            if self.hung_up {
                return None;
            }
            match self.events.recv().ok()? {
                Event::Line(line) => return Some(Incoming::parse(&line)),
                Event::Hangup => self.hung_up = true,
                Event::Output(_) | Event::Detached => {}
            }
        }
    }

    fn write(&self, message: Value) -> io::Result<()> {
        let mut stdout = io::stdout().lock();
        writeln!(stdout, "{message}")?;
        stdout.flush()
    }

    fn respond(
        &self,
        id: Value,
        outcome: Result<Value, RpcError>,
    ) -> io::Result<()> {
        self.write(match outcome {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(error) => {
                json!({"jsonrpc": "2.0", "id": id, "error": error.json()})
            }
        })
    }

    fn notify(&self, method: &str, params: Value) -> io::Result<()> {
        self.write(
            json!({"jsonrpc": "2.0", "method": method, "params": params}),
        )
    }

    /// Sends a host request and waits for its answer, turning away any
    /// client request that arrives meanwhile. A decline (`-32601`) or
    /// any other error becomes an error the plugin sees.
    fn request(&mut self, method: &str, params: Value) -> io::Result<Value> {
        self.next_id += 1;
        let id = json!(format!("h{}", self.next_id));
        self.write(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))?;
        loop {
            match self.next_incoming().ok_or_else(hung_up)? {
                Incoming::Response {
                    id: answered,
                    outcome,
                } if answered == id => {
                    return outcome.map_err(|error| match error.code {
                        -32601 => {
                            io::Error::other(format!("client cannot {method}"))
                        }
                        _ => io::Error::other(error.message),
                    });
                }
                Incoming::Request { id, .. } => self.busy(id)?,
                Incoming::Invalid(error) => {
                    self.respond(Value::Null, Err(error))?
                }
                Incoming::Notification { .. } | Incoming::Response { .. } => {}
            }
        }
    }

    fn busy(&self, id: Value) -> io::Result<()> {
        self.respond(id, Err(RpcError::new(-32002, "busy")))
    }

    /// Runs `argv` on a pseudo-terminal, relaying its output to the client
    /// and the client's keystrokes and resizes back, until it exits.
    fn run_attached(
        &mut self,
        dir: &Path,
        argv: &[String],
        size: TerminalSize,
    ) -> io::Result<Option<i32>> {
        let (program, args) = argv.split_first().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "attach needs a program",
            )
        })?;
        let pty = native_pty_system()
            .openpty(pty_size(&size))
            .map_err(io::Error::other)?;
        let mut command = CommandBuilder::new(program);
        command.args(args);
        command.cwd(dir);
        command.env("TERM", "xterm-256color");
        let mut child = pty
            .slave
            .spawn_command(command)
            .map_err(io::Error::other)?;
        drop(pty.slave);
        let mut reader = pty
            .master
            .try_clone_reader()
            .map_err(io::Error::other)?;
        let mut writer = pty.master.take_writer().map_err(io::Error::other)?;
        let output = self.sender.clone();
        thread::spawn(move || {
            let mut pending = Vec::new();
            let mut buffer = [0; 4096];
            while let Ok(read @ 1..) = reader.read(&mut buffer) {
                pending.extend_from_slice(&buffer[..read]);
                let (text, rest) = decode(&pending);
                pending = rest.to_vec();
                if output.send(Event::Output(text)).is_err() {
                    return;
                }
            }
            _ = output.send(Event::Detached);
        });
        loop {
            let line = match self.events.recv().map_err(|_| hung_up())? {
                Event::Output(data) => {
                    self.notify("output", json!({"data": data}))?;
                    continue;
                }
                Event::Detached => break,
                Event::Hangup => {
                    self.hung_up = true;
                    _ = child.kill();
                    return Err(hung_up());
                }
                Event::Line(line) => line,
            };
            match Incoming::parse(&line) {
                Incoming::Notification { method, params } => {
                    terminal_input(&*pty.master, &mut writer, &method, params)?
                }
                Incoming::Request { id, .. } => self.busy(id)?,
                Incoming::Invalid(error) => {
                    self.respond(Value::Null, Err(error))?
                }
                Incoming::Response { .. } => {}
            }
        }
        let status = child.wait()?;
        let code = match status.signal() {
            Some(_) => None,
            None => Some(status.exit_code() as i32),
        };
        self.notify("exit", json!({"code": code}))?;
        Ok(code)
    }
}

fn terminal_input(
    master: &dyn MasterPty,
    writer: &mut Box<dyn io::Write + Send>,
    method: &str,
    params: Value,
) -> io::Result<()> {
    match method {
        "input" => {
            let data = params
                .get("data")
                .and_then(Value::as_str)
                .unwrap_or("");
            writer.write_all(data.as_bytes())?;
            writer.flush()
        }
        "resize" => match serde_json::from_value::<TerminalSize>(params) {
            Ok(size) => master
                .resize(pty_size(&size))
                .map_err(io::Error::other),
            Err(_) => Ok(()),
        },
        _ => Ok(()),
    }
}

fn pty_size(size: &TerminalSize) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// The text in `bytes`, with invalid sequences replaced, and the
/// incomplete character at the end, if any, left for the next read.
fn decode(bytes: &[u8]) -> (String, &[u8]) {
    let mut text = String::new();
    let mut rest = bytes;
    loop {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                text.push_str(valid);
                return (text, &[]);
            }
            Err(error) => {
                let (valid, after) = rest.split_at(error.valid_up_to());
                text.push_str(&String::from_utf8_lossy(valid));
                match error.error_len() {
                    None => return (text, after),
                    Some(invalid) => {
                        text.push(char::REPLACEMENT_CHARACTER);
                        rest = &after[invalid..];
                    }
                }
            }
        }
    }
}

fn hung_up() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "client hung up")
}

impl Prompter for Client {
    fn ask(
        &mut self,
        title: &str,
        question: &str,
    ) -> io::Result<Option<String>> {
        let answer =
            self.request("ask", json!({"title": title, "question": question}))?;
        match answer {
            Value::Null => Ok(None),
            Value::String(text) => Ok(Some(text)),
            other => {
                Err(io::Error::other(format!("ask: not a string: {other}")))
            }
        }
    }

    /// Asks again with fresh options each time the client answers
    /// with a new query.
    fn choose(
        &mut self,
        title: &str,
        prompt: &str,
        options: &mut Options,
    ) -> io::Result<Option<String>> {
        let mut query = String::new();
        loop {
            let shown = options(&query)?;
            let params = json!({
                "title": title, "prompt": prompt, "query": query, "options": shown,
            });
            match self.request("choose", params)? {
                Value::Null => return Ok(None),
                Value::String(choice) if shown.contains(&choice) => {
                    return Ok(Some(choice));
                }
                Value::Object(answer) => match answer.get("query") {
                    Some(Value::String(next)) => query = next.clone(),
                    _ => {
                        return Err(io::Error::other(format!(
                            "choose: not a query: {answer:?}"
                        )));
                    }
                },
                other => {
                    return Err(io::Error::other(format!(
                        "choose: not an option: {other}"
                    )));
                }
            }
        }
    }

    fn attach(
        &mut self,
        title: &str,
        dir: &Path,
        argv: &[String],
    ) -> io::Result<Option<Option<i32>>> {
        let params = json!({"title": title, "argv": argv, "dir": dir});
        match self.request("attach", params)? {
            Value::Null => Ok(None),
            size => {
                let size: TerminalSize =
                    serde_json::from_value(size).map_err(|error| {
                        io::Error::other(format!("attach: {error}"))
                    })?;
                self.run_attached(dir, argv, size).map(Some)
            }
        }
    }
}
