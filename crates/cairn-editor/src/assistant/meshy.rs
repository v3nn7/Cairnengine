//! Modular kit pieces from the Meshy service: pieces of an exact size that join on a grid.
use super::{
    forge::{Progress, Report, Update, glb},
    secret,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use cairn_render::gltf_import::{ImportedMesh, import_gltf_bytes};
use glam::{Mat4, Vec3};
use serde_json::{Value, json};
use std::{
    io::Read,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, TryRecvError, channel},
    },
    time::{Duration, Instant},
};

pub const STEPS: [&str; 6] = [
    "Waiting for your yes",
    "Sending the order",
    "Shaping and painting",
    "Downloading",
    "Fitting to the grid",
    "Placing it",
];
/// Credits for a remeshed model with 2K textures, as listed on docs.meshy.ai in January 2027.
pub const PRICE: u32 = 30;
/// Sides of a piece are multiples of this, in meters.
const GRID: f32 = 0.25;
const SERVICE: &str = "https://api.meshy.ai";
const PATIENCE: Duration = Duration::from_secs(20 * 60);
const MAX_MODEL: u64 = 200 * 1024 * 1024;

/// The key of the user, from the settings or from the environment.
pub fn key() -> Option<String> {
    let environment = std::env::var("MESHY_API_KEY").ok();
    environment
        .filter(|k| !k.trim().is_empty())
        .or_else(secret::load)
}

pub fn save_key(key: &str) -> Result<()> {
    secret::save(key)
}

pub fn forget_key() -> Result<()> {
    secret::forget()
}

/// Asks for the credits that are left, without blocking the editor.
pub fn balance() -> Receiver<Result<u64>> {
    let (send, answer) = channel();
    std::thread::spawn(move || {
        let ask = || -> Result<u64> {
            let client = Client::new(SERVICE, key().context("No key is saved.")?);
            let (reply, _) = client.call("GET", "/openapi/v2/balance", None)?;
            reply["balance"].as_u64().context("Meshy sent no balance")
        };
        let _ = send.send(ask());
    });
    answer
}

pub struct Job {
    prompt: String,
    size: Vec3,
    service: &'static str,
    running: Option<(Receiver<Update>, Arc<AtomicBool>)>,
}

impl Job {
    pub fn new(prompt: &str, size: Vec3) -> Result<Self> {
        ensure!(
            key().is_some(),
            "No Meshy key is set. The user can add one in Edit > Preferences > AI."
        );
        Self::order(prompt, size, SERVICE)
    }

    fn order(prompt: &str, size: Vec3, service: &'static str) -> Result<Self> {
        let prompt = prompt.trim();
        ensure!(
            (3..=480).contains(&prompt.chars().count()),
            "a prompt needs 3 to 480 characters"
        );
        ensure!(
            size.is_finite() && size.min_element() >= GRID && size.max_element() <= 32.0,
            "each side of a piece is from {GRID} to 32 meters"
        );
        let snapped = (size / GRID).round() * GRID;
        ensure!(
            snapped.abs_diff_eq(size, 1e-3),
            "the sides of a modular piece are multiples of {GRID} m, such as {snapped}"
        );
        Ok(Self {
            prompt: prompt.to_owned(),
            size: snapped,
            service,
            running: None,
        })
    }

    pub fn size(&self) -> Vec3 {
        self.size
    }

    /// Spends the credits. Call it only after the user agreed.
    pub fn start(&mut self) {
        self.start_with(key().unwrap_or_default());
    }

    fn start_with(&mut self, key: String) {
        if self.running.is_some() {
            return;
        }
        let (send, updates) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            client: Client::new(self.service, key),
            prompt: self.prompt.clone(),
            size: self.size,
            send,
            stop: stop.clone(),
        };
        std::thread::spawn(move || {
            if let Err(e) = worker.run() {
                let _ = worker.send.send(Update::Failed(format!("{e:#}")));
            }
        });
        self.running = Some((updates, stop));
    }

    pub fn next(&self) -> Option<Update> {
        match self.running.as_ref()?.0.try_recv() {
            Ok(update) => Some(update),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Update::Failed("Meshy stopped answering".into()))
            }
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Some((_, stop)) = &self.running {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

/// What the service is asked for. Pieces need flat ends, or their copies leave gaps.
fn order(prompt: &str, size: Vec3) -> Value {
    json!({
        "prompt": format!(
            "Single modular building kit piece for a game: {prompt}. Box-like proportions {} x {} x {} meters \
             (width x height x depth). Straight vertical sides and flat cut ends that join seamlessly with \
             copies of itself, no ground, no base plate, nothing around it, facing front.",
            size.x, size.y, size.z
        ),
        "ai_model": "latest",
        "texture_model": "meshy-7",
        "should_texture": true,
        "enable_pbr": true,
        "should_remesh": true,
        "topology": "triangle",
        "target_polycount": 12000,
        "target_formats": ["glb"],
    })
}

struct Client {
    agent: ureq::Agent,
    service: &'static str,
    key: String,
}

impl Client {
    fn new(service: &'static str, key: String) -> Self {
        // A redirect could carry the key to another host.
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout(Duration::from_secs(60))
            .redirects(0)
            .build();
        Self {
            agent,
            service,
            key: key.trim().to_owned(),
        }
    }

    /// Returns the answer and how long to wait before the next question.
    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<(Value, Duration)> {
        let request = self
            .agent
            .request(method, &format!("{}{path}", self.service))
            .set("Authorization", &format!("Bearer {}", self.key));
        let answer = match body {
            Some(body) => request
                .set("Content-Type", "application/json")
                .send_string(&body.to_string()),
            None => request.call(),
        };
        let answer = match answer {
            Ok(answer) => answer,
            Err(ureq::Error::Status(code, answer)) => {
                let text = answer.into_string().unwrap_or_default();
                let body: Value = serde_json::from_str(&text).unwrap_or_default();
                return Err(Refused {
                    code,
                    text: refusal(code, &body),
                }
                .into());
            }
            Err(ureq::Error::Transport(e)) => {
                return Err(anyhow!("Meshy cannot be reached ({})", e.kind()));
            }
        };
        let wait = answer.header("Retry-After").and_then(|v| v.parse().ok());
        let wait = Duration::from_secs(wait.unwrap_or(5).clamp(1, 30));
        let text = answer.into_string()?;
        if text.trim().is_empty() {
            return Ok((Value::Null, wait));
        }
        Ok((
            serde_json::from_str(&text).context("unreadable answer from Meshy")?,
            wait,
        ))
    }
}

#[derive(Debug)]
struct Refused {
    code: u16,
    text: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::error::Error for Refused {}

fn refusal(status: u16, body: &Value) -> String {
    let said = body["message"].as_str().unwrap_or("no reason given");
    match (status, body["code"].as_str().unwrap_or_default()) {
        (401, _) => "Meshy does not accept the key. Check it in Edit > Preferences > AI.".into(),
        (_, "insufficient_credits") => "There are not enough Meshy credits for this.".into(),
        (_, "plan_upgrade_required") => {
            "This Meshy plan has no API access. It needs Pro or higher.".into()
        }
        (_, "credit_limit_reached") => "The credit limit of this Meshy key is used up.".into(),
        (429, _) => "Meshy is busy with other tasks of this account. Try again in a moment.".into(),
        _ => format!("Meshy refused ({status}): {said}"),
    }
}

struct Worker {
    client: Client,
    prompt: String,
    size: Vec3,
    send: Sender<Update>,
    stop: Arc<AtomicBool>,
}

impl Worker {
    fn tell(&self, step: usize, done: f32, detail: impl Into<String>) {
        let _ = self.send.send(Update::Progress(Progress {
            step,
            detail: detail.into(),
            done,
            needed: true,
            mesh: None,
        }));
    }

    fn run(&self) -> Result<()> {
        self.tell(1, 0.02, "Sending the order to Meshy");
        let body = order(&self.prompt, self.size);
        let (task, wait) = self
            .client
            .call("POST", "/openapi/v2/text-to-3d", Some(&body))?;
        let id = task["id"].as_str().or(task["result"].as_str());
        let id = id.context("Meshy gave the task no id")?;
        ensure!(
            id.len() <= 80
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "Meshy gave the task a strange id"
        );
        log::info!("Meshy task {id}");
        let url = self.wait(id, wait)?;
        self.tell(3, 0.86, "Downloading the model");
        let raw = self.download(&url)?;
        self.tell(
            4,
            0.94,
            format!("{} x {} x {} m", self.size.x, self.size.y, self.size.z),
        );
        let (glb, mesh) = fit(&raw, self.size)?;
        let (low, high) = mesh.bounds().unwrap_or_default();
        let report = Report {
            parts: 1,
            triangles: mesh.indices.len() / 3,
            low,
            high,
            loose: Vec::new(),
        };
        self.tell(5, 1.0, "Placing it");
        let _ = self.send.send(Update::Finished {
            glb,
            mesh: Box::new(mesh),
            report,
        });
        Ok(())
    }

    /// Waits for the finished model and returns where it is.
    fn wait(&self, id: &str, first: Duration) -> Result<String> {
        let path = format!("/openapi/v2/tasks/{id}");
        let begun = Instant::now();
        let (mut pause, mut failures) = (first, 0);
        loop {
            let until = Instant::now() + pause;
            while Instant::now() < until {
                if self.stop.load(Ordering::Relaxed) {
                    // Only a task that has not begun can still be taken back.
                    let _ = self.client.call("DELETE", &path, None);
                    bail!("stopped");
                }
                std::thread::sleep(Duration::from_millis(50).min(pause));
            }
            ensure!(
                begun.elapsed() < PATIENCE,
                "Meshy has not finished after 20 minutes. The model will be in your Meshy account."
            );
            let (task, next) = match self.client.call("GET", &path, None) {
                Ok(answer) => answer,
                // The task is paid for, so a short interruption must not lose it.
                Err(e)
                    if failures < 5
                        && e.downcast_ref::<Refused>()
                            .is_none_or(|r| r.code == 429 || r.code >= 500) =>
                {
                    failures += 1;
                    continue;
                }
                Err(e) => return Err(e),
            };
            (pause, failures) = (next, 0);
            match task["status"].as_str().unwrap_or_default() {
                "SUCCEEDED" => {
                    let url = task["output"]["model_urls"]["glb"].as_str();
                    return Ok(url.context("Meshy made no GLB model")?.to_owned());
                }
                "FAILED" | "CANCELED" => {
                    let why = task["task_error"]["message"]
                        .as_str()
                        .unwrap_or("no reason given");
                    bail!("Meshy could not make this piece: {why}");
                }
                status => {
                    let percent = task["progress"].as_u64().unwrap_or(0).min(100);
                    let detail = match status {
                        "PENDING" => "In the queue".into(),
                        _ => format!("{percent}%"),
                    };
                    self.tell(2, 0.05 + percent as f32 * 0.008, detail);
                }
            }
        }
    }

    /// The address is signed, so the key stays at home.
    fn download(&self, url: &str) -> Result<Vec<u8>> {
        let home = self.client.service.starts_with("http://127.0.0.1:")
            && url.starts_with(self.client.service);
        ensure!(
            url.starts_with("https://") || home,
            "Meshy sent an unsafe download address"
        );
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout(Duration::from_secs(300))
            .build();
        let answer = agent.get(url).call().map_err(|e| match e {
            ureq::Error::Status(code, _) => anyhow!("The download was refused ({code})"),
            ureq::Error::Transport(e) => anyhow!("The download failed ({})", e.kind()),
        })?;
        let mut bytes = Vec::new();
        answer
            .into_reader()
            .take(MAX_MODEL + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= MAX_MODEL, "the model is too large");
        Ok(bytes)
    }
}

/// Stretches a model to fill the size exactly, with the middle of its base at the origin.
fn fit(file: &[u8], size: Vec3) -> Result<(Vec<u8>, ImportedMesh)> {
    let (mut doc, bin) = glb::unpack(file)?;
    let (lo, hi) = import_gltf_bytes(file, None)?
        .bounds()
        .context("the model is empty")?;
    let have = (hi - lo).max(Vec3::splat(1e-4));
    // A wall that was made edge-on is turned by a quarter.
    let wide = |v: Vec3| v.x > v.z * 1.2;
    let deep = |v: Vec3| v.z > v.x * 1.2;
    let turned = (wide(size) && deep(have)) || (deep(size) && wide(have));
    let center = Vec3::new((lo.x + hi.x) * 0.5, lo.y, (lo.z + hi.z) * 0.5);
    let (turn, have) = if turned {
        (
            Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2),
            Vec3::new(have.z, have.y, have.x),
        )
    } else {
        (Mat4::IDENTITY, have)
    };
    let matrix = Mat4::from_scale(size / have) * turn * Mat4::from_translation(-center);
    let scene = doc["scene"].as_u64().unwrap_or(0) as usize;
    let roots = doc["scenes"][scene]["nodes"].clone();
    ensure!(
        roots.as_array().is_some_and(|r| !r.is_empty()),
        "the model has no scene"
    );
    let nodes = doc["nodes"]
        .as_array_mut()
        .context("the model has no nodes")?;
    nodes.push(json!({"name": "Grid", "children": roots, "matrix": matrix.to_cols_array()}));
    let root = nodes.len() - 1;
    doc["scenes"][scene]["nodes"] = json!([root]);
    let out = glb::pack(&doc, bin)?;
    let mesh = import_gltf_bytes(&out, None)?;
    Ok((out, mesh))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::Mutex,
    };

    fn plank() -> Vec<u8> {
        let parts =
            json!([{"name": "a", "shape": "box", "size": [0.2, 1.5, 1.0], "position": [3, 2, 1]}]);
        let forge =
            super::super::forge::Forge::start(serde_json::from_value(parts).unwrap()).unwrap();
        loop {
            match forge.next() {
                Some(Update::Finished { glb, .. }) => return glb,
                Some(Update::Failed(e)) => panic!("{e}"),
                _ => std::thread::sleep(Duration::from_millis(2)),
            }
        }
    }

    /// A stand-in for the service that answers each request with the next reply.
    fn service(replies: Vec<(u16, Vec<u8>)>) -> (&'static str, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let home: &'static str = format!("http://{}", listener.local_addr().unwrap()).leak();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let notes = heard.clone();
        std::thread::spawn(move || {
            for (code, body) in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut head, mut size) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                        size = v.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                    head += &line;
                }
                let mut sent = vec![0; size];
                reader.read_exact(&mut sent).unwrap();
                notes
                    .lock()
                    .unwrap()
                    .push(head + &String::from_utf8_lossy(&sent));
                let body = String::from_utf8(body.clone())
                    .map_or(body, |t| t.replace("HOME", home).into_bytes());
                let length = body.len();
                write!(stream, "HTTP/1.1 {code} X\r\nContent-Length: {length}\r\nRetry-After: 1\r\nConnection: close\r\n\r\n").unwrap();
                stream.write_all(&body).unwrap();
            }
        });
        (home, heard)
    }

    fn finish(service: &'static str) -> Result<(ImportedMesh, Vec<usize>), String> {
        let mut job = Job::order("old brick wall", Vec3::new(2.0, 3.0, 0.25), service).unwrap();
        job.start_with("test_key_0123456789".into());
        let mut steps = Vec::new();
        let begun = Instant::now();
        while begun.elapsed() < Duration::from_secs(30) {
            match job.next() {
                Some(Update::Progress(p)) => steps.push(p.step),
                Some(Update::Finished { mesh, .. }) => return Ok((*mesh, steps)),
                Some(Update::Failed(e)) => return Err(e),
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        panic!("no result");
    }

    #[test]
    fn a_piece_is_ordered_awaited_and_fitted() {
        let json = |v: Value| v.to_string().into_bytes();
        let (home, heard) = service(vec![
            (202, json(json!({"id": "task-1", "status": "PENDING"}))),
            (503, Vec::new()),
            (200, json(json!({"status": "IN_PROGRESS", "progress": 40}))),
            (
                200,
                json(
                    json!({"status": "SUCCEEDED", "output": {"model_urls": {"glb": "HOME/file"}}}),
                ),
            ),
            (200, plank()),
        ]);
        let (mesh, steps) = finish(home).unwrap();
        let (lo, hi) = mesh.bounds().unwrap();
        assert!(lo.abs_diff_eq(Vec3::new(-1.0, 0.0, -0.125), 1e-3), "{lo}");
        assert!(hi.abs_diff_eq(Vec3::new(1.0, 3.0, 0.125), 1e-3), "{hi}");
        assert_eq!(steps, [1, 2, 3, 4, 5]);
        let heard = heard.lock().unwrap();
        assert!(heard[0].starts_with("POST /openapi/v2/text-to-3d "));
        assert!(heard[0].contains("Bearer test_key_0123456789") && heard[0].contains("modular"));
        assert!(heard[1].starts_with("GET /openapi/v2/tasks/task-1 "));
        // The file lies elsewhere, where the key has no business.
        assert!(!heard[4].contains("test_key"));
    }

    #[test]
    fn refusals_are_explained() {
        let body = br#"{"code": "insufficient_credits", "message": "x"}"#.to_vec();
        let (home, _) = service(vec![(402, body)]);
        assert!(
            finish(home)
                .unwrap_err()
                .contains("not enough Meshy credits")
        );
        let (home, _) = service(vec![(401, br#"{"message": "no"}"#.to_vec())]);
        assert!(
            finish(home)
                .unwrap_err()
                .contains("does not accept the key")
        );
    }

    #[test]
    fn only_modular_sizes_are_possible() {
        let ok = |size| Job::order("a wall", Vec3::from(size), SERVICE).is_ok();
        assert!(ok([2.0, 3.0, 0.25]) && ok([4.0, 0.25, 4.0]));
        assert!(!ok([2.1, 3.0, 0.25]) && !ok([0.0, 3.0, 1.0]) && !ok([64.0, 3.0, 1.0]));
        let text = order(&"x".repeat(480), Vec3::new(31.75, 31.75, 31.75));
        assert!(text["prompt"].as_str().unwrap().chars().count() <= 800);
    }
}
