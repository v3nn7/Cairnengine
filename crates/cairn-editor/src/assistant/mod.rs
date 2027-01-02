//! The built-in assistant: a chat that runs an installed command line AI and lets it work on the
//! open scene, in full view of the user.
mod cli;
mod forge;
pub mod meshy;
mod models;
mod panel;
mod secret;
mod server;
mod tools;

use super::{EditorState, LogLevel};
use anyhow::{Context, Result, ensure};
use cairn_render::{
    OffscreenTarget, SceneRenderer, gltf_import::ImportedMesh, readback_texture_rgba,
};
use cairn_scene::{FlyCamera, Scene};
use cli::{Event, Program, Run};
use forge::{Forge, Update};
use glam::Vec3;
use serde_json::{Value, json};
use server::{Call, Reply, Server};
use std::{
    collections::{HashMap, VecDeque},
    io::Write,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender},
    time::{Duration, Instant},
};

pub use panel::{View, outline, settings};

/// Shortest time that one state of a growing model stays on screen.
const PACE: Duration = Duration::from_millis(75);
/// How long the card of a finished model stays.
const LINGER: Duration = Duration::from_secs(7);
/// How long a question about credits stays open. Together with the time for a paid model it is
/// shorter than `server::PATIENCE`.
const CONSENT: Duration = Duration::from_secs(10 * 60);
const LOOK: [u32; 2] = [960, 540];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Who {
    User,
    Assistant,
    Note,
    Problem,
}

struct Message {
    who: Who,
    text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Waiting,
    Active,
    Done,
    Skipped,
}

/// The list of steps for the model that is being made, or was made last.
struct Card {
    name: String,
    steps: Vec<(&'static str, Mark)>,
    detail: String,
    done: f32,
    /// Object in the scene, once there is something to see.
    id: Option<u64>,
    finished: Option<Instant>,
    /// Credits that wait for the consent of the user.
    price: Option<u32>,
}

impl Card {
    fn new(name: &str, steps: &[&'static str]) -> Self {
        Self {
            name: name.to_owned(),
            steps: steps.iter().map(|s| (*s, Mark::Waiting)).collect(),
            detail: String::new(),
            done: 0.0,
            id: None,
            finished: None,
            price: None,
        }
    }

    fn advance(&mut self, step: usize, needed: bool, done: f32, detail: String) {
        for (i, (_, mark)) in self.steps.iter_mut().enumerate() {
            if i < step && *mark != Mark::Skipped {
                *mark = Mark::Done;
            } else if i == step {
                *mark = if needed { Mark::Active } else { Mark::Skipped };
            }
        }
        if needed {
            self.detail = detail;
        }
        self.done = done;
    }

    fn finish(&mut self, detail: String) {
        for (_, mark) in &mut self.steps {
            if *mark != Mark::Skipped {
                *mark = Mark::Done;
            }
        }
        (self.detail, self.done) = (detail, 1.0);
        self.finished = Some(Instant::now());
    }

    fn step(&self) -> &'static str {
        let active = self.steps.iter().find(|(_, m)| *m == Mark::Active);
        active.map_or(
            if self.finished.is_some() {
                "Done"
            } else {
                "Starting"
            },
            |s| s.0,
        )
    }
}

enum Work {
    Forge(Forge),
    Meshy(meshy::Job),
}

/// A model on its way into the scene.
struct Build {
    work: Work,
    name: String,
    path: String,
    position: Vec3,
    turn: f32,
    solid: bool,
    replaces: Option<u64>,
    reply: Sender<Reply>,
    last: Instant,
}

/// Whether the view turns to what is being made.
struct Follow(bool);

impl Default for Follow {
    fn default() -> Self {
        Self(true)
    }
}

struct Draft {
    tool: String,
    text: String,
}

impl Draft {
    /// What the assistant is writing, read from the unfinished call.
    fn title(&self) -> String {
        if self.tool != "build_model" {
            return label(&self.tool).to_owned();
        }
        let name = self
            .text
            .split("\"name\"")
            .nth(1)
            .and_then(|t| t.split('"').nth(1));
        let parts = self.text.matches("\"shape\"").count();
        match name.filter(|_| parts > 0) {
            Some(name) => format!("Planning {}: {parts} parts", name.replace('_', " ")),
            None => "Planning a model".into(),
        }
    }
}

fn label(tool: &str) -> &'static str {
    match tool {
        "scene_overview" => "Reading the scene",
        "look" => "Looking at the scene",
        "build_model" => "Building a model",
        "add_objects" => "Adding objects",
        "edit_objects" => "Adjusting objects",
        "delete_objects" => "Removing objects",
        "set_environment" => "Changing the light",
        "show" => "Turning the view",
        "generate_module" => "Generating a module",
        _ => "Working",
    }
}

struct Entry {
    at: Duration,
    text: String,
    failed: bool,
}

/// What the page in the settings shows.
#[derive(Default)]
struct Settings {
    saved: Option<bool>,
    note: String,
    check: Option<Receiver<Result<u64>>>,
}

#[derive(Default)]
pub struct Assistant {
    choice: models::Choice,
    /// Models by program, once they are known.
    models: HashMap<Program, Vec<models::Model>>,
    asking: Option<(Program, Receiver<Vec<models::Model>>)>,
    /// Installed programs, looked up when the chat opens for the first time.
    installed: Option<Vec<Program>>,
    messages: Vec<Message>,
    input: String,
    /// What the user asked for and has not been sent yet.
    requests: VecDeque<String>,
    stop: bool,
    /// Lives as long as the run, so that a stopped program has nobody to call.
    server: Option<Server>,
    run: Option<Run>,
    session: Option<(Program, String)>,
    paragraph: bool,
    draft: Option<Draft>,
    queue: Vec<Call>,
    build: Option<Build>,
    card: Option<Card>,
    started: Option<Instant>,
    took: Duration,
    log: Vec<Entry>,
    /// The scene of before this turn is on the undo stack.
    recorded: bool,
    follow: Follow,
    flight: Option<FlyCamera>,
    /// Areas of the viewport that belong to cards, in which clicks do not reach the scene.
    covers: Vec<rimgui::Rect>,
    scroll: bool,
    /// Frames for which the chat still moves to its end.
    settle: u8,
    /// The user closed the task in the corner for this turn.
    hidden: bool,
    consent: Option<bool>,
    settings: Settings,
}

impl Assistant {
    /// An assistant that begins with requests, such as those from the command line.
    pub fn new(requests: Vec<String>, program: Option<&str>) -> Self {
        let named = |p: &Program| {
            let label = p.label().to_lowercase();
            program.is_some_and(|n| label.starts_with(&n.to_lowercase()))
        };
        let mut choice = models::Choice::load();
        if let Some(program) = Program::ALL.into_iter().find(named) {
            choice.program = program;
        }
        Self {
            choice,
            requests: requests.into(),
            ..Self::default()
        }
    }

    pub fn busy(&self) -> bool {
        self.run.is_some()
    }

    /// Whether a card lies between the pointer and the scene.
    pub fn covers(&self, point: rimgui::Vec2) -> bool {
        self.covers.iter().any(|r| r.contains(point))
    }

    /// The scene without a model that is still being made, for saving. Its file does not exist yet.
    pub fn settled(&self, scene: &Scene) -> Option<Scene> {
        let build = self.build.as_ref()?;
        let mut scene = scene.clone();
        if let Some(id) = self.card.as_ref().and_then(|c| c.id) {
            scene.delete_entity_recursive(id);
        }
        if let Some(old) = scene
            .entities
            .iter_mut()
            .find(|e| Some(e.id) == build.replaces)
        {
            old.visible = true;
        }
        Some(scene)
    }

    /// Sends a message as if the user had typed it.
    pub fn ask(&mut self, text: impl Into<String>) {
        self.requests.push_back(text.into());
    }

    fn say(&mut self, who: Who, text: impl Into<String>) {
        self.messages.push(Message {
            who,
            text: text.into(),
        });
        self.scroll = true;
    }

    fn note(&mut self, text: impl Into<String>, failed: bool) {
        let at = self.started.map_or(Duration::ZERO, |s| s.elapsed());
        self.log.push(Entry {
            at,
            text: text.into(),
            failed,
        });
        let extra = self.log.len().saturating_sub(40);
        self.log.drain(..extra);
    }

    /// Headline of the task in the corner.
    fn title(&self) -> String {
        if let (Some(card), Some(_)) = (&self.card, &self.build) {
            return format!("Building a model: {}", card.name);
        }
        match &self.draft {
            Some(draft) => draft.title(),
            None if self.busy() => "Thinking".into(),
            None => "Done".into(),
        }
    }

    fn start(&mut self, prompt: &str, context: &str) -> Result<()> {
        let server = Server::start(tools::list(meshy::key().is_some()))?;
        // The folder belongs to the user and stays the same, as the programs find earlier
        // conversations by it.
        let folder = crate::prefs_store::PreferencesIndex::default_path();
        ensure!(folder.is_absolute(), "There is no folder for settings.");
        let folder = folder.with_file_name("assistant");
        let session = self
            .session
            .as_ref()
            .filter(|(p, _)| *p == self.choice.program);
        let prompt = format!("{prompt}\n\n[{context}]");
        let run = Run::start(
            &server,
            &cli::Request {
                program: self.choice.program,
                prompt: &prompt,
                instructions: tools::INSTRUCTIONS,
                session: session.map(|(_, id)| id.as_str()),
                model: self.choice.model(),
                folder: &folder,
            },
        )?;
        self.run = Some(run);
        self.server = Some(server);
        self.started = Some(Instant::now());
        (self.paragraph, self.recorded, self.hidden) = (true, false, false);
        self.log.clear();
        Ok(())
    }

    fn end(&mut self) {
        self.run = None;
        self.server = None;
        self.draft = None;
        self.queue.clear();
        self.took = self.started.map_or(Duration::ZERO, |s| s.elapsed());
    }

    fn hear(&mut self, event: Event) {
        match event {
            Event::Session(id) => self.session = Some((self.choice.program, id)),
            Event::Paragraph => {
                self.draft = None;
                self.paragraph = true;
            }
            Event::Text(text) => {
                if std::mem::take(&mut self.paragraph) {
                    self.say(Who::Assistant, "");
                }
                if let Some(last) = self.messages.last_mut() {
                    last.text.push_str(&text);
                }
                self.scroll = true;
            }
            Event::Draft { tool } => {
                self.draft = Some(Draft {
                    tool,
                    text: String::new(),
                });
            }
            Event::DraftText(text) => {
                if let Some(draft) = &mut self.draft {
                    draft.text.push_str(&text);
                }
            }
            Event::Failed(reason) => self.say(Who::Problem, reason),
            Event::Ended => self.end(),
        }
    }
}

fn file_stem(path: &str) -> &str {
    Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(path)
}

/// Model files of the project, as paths that a scene stores.
fn models(root: &Path) -> Vec<String> {
    fn visit(root: &Path, folder: &Path, depth: usize, out: &mut Vec<String>) {
        let Ok(list) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in list.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let hidden = name.to_string_lossy().starts_with('.');
            if hidden || name == "target" || out.len() >= 400 {
                continue;
            }
            if path.is_dir() && depth < 6 {
                visit(root, &path, depth + 1, out);
            } else if path.extension().is_some_and(|e| e == "glb" || e == "gltf")
                && let Ok(relative) = path.strip_prefix(root)
            {
                out.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    visit(root, root, 0, &mut out);
    out.sort();
    out
}

/// A free file for a new model.
fn new_path(root: &Path, name: &str) -> String {
    let plain: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    let plain = Some(plain.trim_matches('_'))
        .filter(|p| !p.is_empty())
        .unwrap_or("model");
    (1..)
        .map(|i| match i {
            1 => format!("assets/ai/{plain}.glb"),
            _ => format!("assets/ai/{plain}_{i}.glb"),
        })
        .find(|p| !root.join(p).exists())
        .unwrap_or_default()
}

/// Runs the assistant for one frame. Call it before the scene is drawn.
pub fn poll(state: &mut EditorState, dt: f32) {
    // The assistant changes the editor that owns it.
    let mut a = std::mem::take(&mut state.assistant);
    step(&mut a, state);
    fly(&mut a, state, dt);
    state.assistant = a;
}

/// Ends all work on the present scene. Call it before another scene takes its place, as the work
/// knows objects by numbers that mean something else there.
pub fn leave_scene(state: &mut EditorState) {
    let mut a = std::mem::take(&mut state.assistant);
    a.requests.clear();
    if let Some(build) = a.build.take() {
        discard(&mut a, state, &build);
    }
    if a.busy() {
        a.end();
        a.say(Who::Note, "Stopped, because another scene was opened.");
    }
    (a.card, a.flight, a.stop) = (None, None, false);
    state.assistant = a;
}

fn step(a: &mut Assistant, state: &mut EditorState) {
    if a.stop {
        a.requests.clear();
        if a.busy() {
            a.end();
            a.say(Who::Note, "Stopped.");
        }
        // The running game is a copy, and the unfinished model is in the original.
        if !state.is_playing {
            a.stop = false;
            if let Some(build) = a.build.take() {
                discard(a, state, &build);
            }
        }
    }
    if !a.busy()
        && let Some(prompt) = a.requests.pop_front()
    {
        a.say(Who::User, &prompt);
        if let Err(e) = a.start(&prompt, &context(state)) {
            a.say(Who::Problem, format!("{e:#}"));
        }
    }
    while let Some(event) = a.run.as_ref().and_then(Run::next_event) {
        a.hear(event);
    }
    while let Some(call) = a.server.as_ref().and_then(Server::next_call) {
        a.queue.push(call);
    }
    // The program is gone, so nobody waits for a model that the user has not agreed to pay.
    let unpaid = a.card.as_ref().is_some_and(|c| c.price.is_some());
    if unpaid
        && !a.busy()
        && !state.is_playing
        && let Some(build) = a.build.take()
    {
        discard(a, state, &build);
    }
    if !state.is_playing
        && let Some(build) = a.build.take()
    {
        a.build = grow(a, state, build);
    }
    let over = a.card.as_ref().and_then(|c| c.finished);
    if over.is_some_and(|t| t.elapsed() > LINGER) {
        a.card = None;
    }
    while a.build.is_none() && !a.queue.is_empty() {
        let call = a.queue.remove(0);
        a.draft = None;
        let (name, args, reply) = (call.name, call.args, call.reply);
        let answer = if state.is_playing {
            Err(anyhow::anyhow!(
                "The game is running. Ask the user to stop Play first."
            ))
        } else {
            carry_out(a, state, &name, &args, &reply)
        };
        match answer {
            Ok(Some(answer)) => {
                let text = match name.as_str() {
                    "scene_overview" => "Read the scene".into(),
                    "look" => "Looked at the scene".into(),
                    "show" => "Turned the view".into(),
                    _ => first_line(&answer.text),
                };
                a.note(text, false);
                let _ = reply.send(answer);
            }
            Ok(None) => {}
            Err(e) => {
                let text = format!("{e:#}");
                a.note(format!("{}: {}", label(&name), first_line(&text)), true);
                let _ = reply.send(Reply::error(text));
            }
        }
    }
}

fn first_line(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    if line.starts_with('{') {
        return "Done".into();
    }
    line.chars().take(90).collect()
}

/// What the user has in front of them, so that "this one" means something.
fn context(state: &EditorState) -> String {
    let selected = state
        .selected_entity_id
        .and_then(|id| state.scene.entities.iter().find(|e| e.id == id))
        .map_or("nothing".into(), |e| format!("\"{}\", id {}", e.name, e.id));
    format!(
        "Selected by the user: {selected}. {}",
        view_text(&state.camera)
    )
}

fn view_text(camera: &FlyCamera) -> String {
    let (p, f) = (camera.position, camera.forward());
    let ground = if f.y < -0.02 {
        let hit = p + f * (p.y / -f.y).min(60.0);
        format!(
            " The view meets the ground near [{:.1}, 0, {:.1}].",
            hit.x, hit.z
        )
    } else {
        String::new()
    };
    format!(
        "Camera at [{:.1}, {:.1}, {:.1}], looking along [{:.2}, {:.2}, {:.2}].{ground}",
        p.x, p.y, p.z, f.x, f.y, f.z
    )
}

fn record(a: &mut Assistant, state: &mut EditorState) {
    // The user may have saved since the first change of this turn.
    state.dirty = true;
    if !a.recorded {
        state.push_undo();
        a.recorded = true;
    }
}

fn root(state: &EditorState) -> Result<PathBuf> {
    let project = state.project.as_ref();
    Ok(project
        .context("Open a project first. Models need a place to be saved.")?
        .root_dir
        .clone())
}

fn carry_out(
    a: &mut Assistant,
    state: &mut EditorState,
    name: &str,
    args: &Value,
    reply: &Sender<Reply>,
) -> Result<Option<Reply>> {
    let known = |state: &EditorState| root(state).map(|r| models(&r)).unwrap_or_default();
    match name {
        "scene_overview" => {
            let list = known(state);
            let bounds = |path: &str| state.scene_renderer.model_bounds(path);
            let view = json!(view_text(&state.camera));
            let text = tools::overview(&state.scene, &bounds, &list, view).to_string();
            return Ok(Some(Reply::text(text)));
        }
        "look" => {
            let camera = look_camera(state, args)?;
            let jpeg = picture(state, &camera)?;
            return Ok(Some(Reply {
                text: "This is how it looks now.".into(),
                jpeg: Some(jpeg),
                failed: false,
            }));
        }
        "show" => {
            let id = args["id"].as_u64().context("id")?;
            let (center, radius) = frame(&state.scene, &state.scene_renderer, id)?;
            a.flight = Some(view_of(&state.camera, center, radius));
            return Ok(Some(Reply::text("The user sees it now.")));
        }
        "build_model" => {
            build(a, state, args, reply)?;
            return Ok(None);
        }
        "generate_module" => {
            generate(a, state, args, reply)?;
            return Ok(None);
        }
        _ => {}
    }
    let list = known(state);
    let mut next = state.scene.clone();
    let renderer = &state.scene_renderer;
    let text = tools::change(&mut next, name, args, &list, &|path| {
        renderer.model_bounds(path)
    })?;
    record(a, state);
    state.scene = next;
    let gone = |id| !state.scene.entities.iter().any(|e| e.id == id);
    if state.selected_entity_id.is_some_and(gone) {
        state.selected_entity_id = None;
    }
    Ok(Some(Reply::text(text)))
}

/// Middle and radius of an object in the world.
fn frame(scene: &Scene, renderer: &SceneRenderer, id: u64) -> Result<(Vec3, f32)> {
    let e = scene.entities.iter().find(|e| e.id == id);
    let e = e.with_context(|| format!("there is no object with id {id}"))?;
    let (lo, hi) = e
        .mesh_path
        .as_deref()
        .and_then(|p| renderer.model_bounds(p))
        .unwrap_or((Vec3::splat(-0.5), Vec3::splat(0.5)));
    let m = scene.world_matrix(id);
    let half = m.transform_vector3((hi - lo) * 0.5).length();
    Ok((m.transform_point3((lo + hi) * 0.5), half.clamp(0.2, 500.0)))
}

/// A view from slightly above that fits a ball of the radius, close to the present direction.
fn view_of(from: &FlyCamera, center: Vec3, radius: f32) -> FlyCamera {
    let mut camera = from.clone();
    camera.is_2d = false;
    camera.pitch = -0.33;
    let distance = radius / (camera.fov_y_radians * 0.5).sin().max(0.1) * 1.12;
    camera.position = center - camera.forward() * distance;
    camera.position.y = camera.position.y.max(0.3);
    camera
}

fn aim(camera: &mut FlyCamera, at: Vec3) {
    if let Some(d) = (at - camera.position).try_normalize() {
        camera.yaw = d.z.atan2(d.x);
        camera.pitch = d.y.clamp(-0.999, 0.999).asin();
    }
}

fn look_camera(state: &EditorState, args: &Value) -> Result<FlyCamera> {
    let point = |key: &str| -> Result<Option<Vec3>> {
        let v = &args[key];
        let read = (!v.is_null()).then(|| serde_json::from_value::<Vec3>(v.clone()));
        let p = read.transpose().with_context(|| key.to_owned())?;
        ensure!(p.is_none_or(|p| p.is_finite()), "{key} must be finite");
        Ok(p)
    };
    let mut camera = state.camera.clone();
    if let Some(id) = args["around"].as_u64() {
        let (center, radius) = frame(&state.scene, &state.scene_renderer, id)?;
        camera = view_of(&camera, center, radius);
    }
    if let Some(from) = point("from")? {
        camera.position = from;
    }
    if let Some(at) = point("at")? {
        aim(&mut camera, at);
    }
    Ok(camera)
}

/// Draws the scene from a camera of its own.
fn picture(state: &mut EditorState, camera: &FlyCamera) -> Result<Vec<u8>> {
    let gpu = &state.gpu;
    let [w, h] = LOOK;
    let format = gpu.surface_config.format;
    let target = OffscreenTarget::new(&gpu.device, w, h, format);
    state.scene_renderer.set_show_grid(false);
    // The first frames of a new view are still rough.
    for _ in 0..6 {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        state.scene_renderer.render_to_view(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &target.view,
            &target.depth.view,
            w,
            h,
            camera,
            &state.scene,
        );
        gpu.queue.submit([encoder.finish()]);
    }
    let mut bytes = readback_texture_rgba(&gpu.device, &gpu.queue, &target.texture, w, h);
    use wgpu::TextureFormat::{Bgra8Unorm, Bgra8UnormSrgb};
    if matches!(format, Bgra8Unorm | Bgra8UnormSrgb) {
        for px in bytes.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
    }
    let image = image::RgbaImage::from_raw(w, h, bytes).context("picture size")?;
    let image = image::DynamicImage::ImageRgba8(image).to_rgb8();
    let mut out = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 84);
    image.write_with_encoder(encoder)?;
    Ok(out)
}

fn vec3(args: &Value, key: &str) -> Result<Vec3> {
    let v: Vec3 = serde_json::from_value(args[key].clone()).with_context(|| key.to_owned())?;
    ensure!(
        v.is_finite() && v.abs().max_element() <= 1e5,
        "{key} is out of range"
    );
    Ok(v)
}

fn angle(args: &Value, key: &str) -> Result<f32> {
    let v = args[key].as_f64().unwrap_or(0.0);
    ensure!(v.abs() <= 36_000.0, "{key} is out of range");
    Ok(v as f32)
}

fn model_name(args: &Value) -> Result<String> {
    let name = args["name"].as_str().unwrap_or_default().trim();
    ensure!(
        (1..=60).contains(&name.chars().count()),
        "a name needs 1 to 60 characters"
    );
    Ok(name.to_owned())
}

fn build(
    a: &mut Assistant,
    state: &mut EditorState,
    args: &Value,
    reply: &Sender<Reply>,
) -> Result<()> {
    let root = root(state)?;
    let name = model_name(args)?;
    let position = vec3(args, "position")?;
    let turn = angle(args, "rotation_y")?;
    let parts: Vec<forge::Part> = serde_json::from_value(args["parts"].clone()).context("parts")?;
    let replaces = args["replace"].as_u64();
    if let Some(id) = replaces {
        frame(&state.scene, &state.scene_renderer, id)?;
    }
    let radius = forge::radius(&parts)?;
    let forge = Forge::start(parts)?;
    record(a, state);
    if let Some(old) = state
        .scene
        .entities
        .iter_mut()
        .find(|e| Some(e.id) == replaces)
    {
        old.visible = false;
    }
    a.card = Some(Card::new(&name, &forge::STEPS));
    if a.follow.0 {
        let center = position + Vec3::Y * radius * 0.5;
        a.flight = Some(view_of(&state.camera, center, radius));
    }
    a.build = Some(Build {
        work: Work::Forge(forge),
        path: new_path(&root, &name),
        name,
        position,
        turn,
        solid: args["solid"].as_bool().unwrap_or(true),
        replaces,
        reply: reply.clone(),
        last: Instant::now(),
    });
    Ok(())
}

fn generate(
    a: &mut Assistant,
    state: &mut EditorState,
    args: &Value,
    reply: &Sender<Reply>,
) -> Result<()> {
    let root = root(state)?;
    let name = model_name(args)?;
    let position = vec3(args, "position")?;
    let job = meshy::Job::new(
        args["prompt"].as_str().unwrap_or_default(),
        vec3(args, "size")?,
    )?;
    let mut card = Card::new(&name, &meshy::STEPS);
    card.price = Some(meshy::PRICE);
    card.advance(0, true, 0.0, format!("Uses {} Meshy credits", meshy::PRICE));
    a.card = Some(card);
    a.consent = None;
    a.build = Some(Build {
        work: Work::Meshy(job),
        path: new_path(&root, &name),
        name,
        position,
        turn: 0.0,
        solid: true,
        replaces: None,
        reply: reply.clone(),
        last: Instant::now(),
    });
    Ok(())
}

/// Puts the present state of the model on screen.
fn present(
    a: &mut Assistant,
    state: &mut EditorState,
    build: &Build,
    mesh: ImportedMesh,
    last: bool,
) {
    let gpu = &state.gpu;
    state
        .scene_renderer
        .replace_mesh(&gpu.device, &gpu.queue, &build.path, mesh, last);
    let Some(card) = &mut a.card else { return };
    if card.id.is_none() {
        let id = state
            .scene
            .add_cube(build.name.replace('_', " "), build.position);
        if let Some(e) = state.scene.entities.iter_mut().find(|e| e.id == id) {
            e.mesh_path = Some(build.path.clone());
            e.rotation_deg.y = build.turn;
        }
        card.id = Some(id);
        state.selected_entity_id = None;
    }
}

/// Takes the next step of the model. Returns the build unless it is over.
fn grow(a: &mut Assistant, state: &mut EditorState, mut build: Build) -> Option<Build> {
    if build.last.elapsed() < PACE {
        return Some(build);
    }
    let update = match &mut build.work {
        Work::Forge(forge) => forge.next(),
        Work::Meshy(job) => {
            if let Some(agreed) = a.consent.take() {
                if let Some(card) = &mut a.card {
                    card.price = None;
                }
                if agreed {
                    job.start();
                } else {
                    discard(a, state, &build);
                    let text = "The user does not want to spend credits on this.";
                    let _ = build.reply.send(Reply::error(text));
                    return None;
                }
            }
            let waits = a.card.as_ref().is_some_and(|c| c.price.is_some());
            if waits && build.last.elapsed() > CONSENT {
                let text = "The user did not answer, so no credits were spent.";
                fail(a, state, &build, text.into());
                return None;
            }
            job.next()
        }
    };
    let Some(update) = update else {
        return Some(build);
    };
    build.last = Instant::now();
    match update {
        Update::Progress(p) => {
            if let Some(mesh) = p.mesh {
                present(a, state, &build, mesh, false);
            }
            if let Some(card) = &mut a.card {
                card.advance(p.step, p.needed, p.done, p.detail);
            }
            Some(build)
        }
        Update::Finished { glb, mesh, report } => {
            let result = finish(a, state, &build, &glb, *mesh);
            match result {
                Ok(id) => {
                    let size = report.high - report.low;
                    let mut text = format!(
                        "{} is in the scene with id {id}: {} parts, {} triangles, {:.2} x {:.2} x {:.2} m.",
                        build.name, report.parts, report.triangles, size.x, size.y, size.z
                    );
                    if !report.loose.is_empty() {
                        text += &format!(
                            " These parts float without touching the rest: {}.",
                            report.loose.join(", ")
                        );
                    }
                    if report.low.y.abs() > 0.05 {
                        text +=
                            &format!(" Its lowest point is {:.2} m from the base.", report.low.y);
                    }
                    let name = build.name.replace('_', " ");
                    a.note(format!("Built {name}, {} parts", report.parts), false);
                    let _ = build.reply.send(Reply::text(text));
                }
                Err(e) => fail(a, state, &build, format!("{e:#}")),
            }
            None
        }
        Update::Failed(reason) => {
            fail(a, state, &build, reason);
            None
        }
    }
}

/// Writes a new model into the project. Links that lead out of it are refused, and so is a file
/// that appeared in the meantime.
fn store(root: &Path, path: &str, bytes: &[u8]) -> Result<()> {
    let root = root.canonicalize()?;
    let file = root.join(path);
    let mut folder = root.clone();
    for name in Path::new(path).parent().into_iter().flatten() {
        folder.push(name);
        match std::fs::create_dir(&folder) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
        let real = folder.canonicalize()?;
        ensure!(
            real.is_dir() && real.starts_with(&root),
            "{} leads out of the project",
            folder.display()
        );
    }
    std::fs::File::create_new(&file)
        .and_then(|mut f| f.write_all(bytes))
        .with_context(|| format!("cannot write {}", file.display()))
}

fn finish(
    a: &mut Assistant,
    state: &mut EditorState,
    build: &Build,
    glb: &[u8],
    mesh: ImportedMesh,
) -> Result<u64> {
    if let Some(id) = a.card.as_ref().and_then(|c| c.id) {
        frame(&state.scene, &state.scene_renderer, id)
            .context("the model was deleted while it was built")?;
    }
    store(&root(state)?, &build.path, glb)?;
    record(a, state);
    present(a, state, build, mesh, true);
    let id = a
        .card
        .as_ref()
        .and_then(|c| c.id)
        .context("the model is gone")?;
    let bounds = state.scene_renderer.model_bounds(&build.path);
    let e = state.scene.entities.iter_mut().find(|e| e.id == id);
    let e = e.context("the model was deleted while it was built")?;
    e.is_static = true;
    if build.solid {
        e.box_collider = Some(tools::collider(e, bounds));
    }
    if let Some(old) = build.replaces {
        state.scene.delete_entity_recursive(old);
    }
    state.selected_entity_id = Some(id);
    if let Some(browser) = state.browser.as_mut() {
        browser.refresh();
    }
    if let Some(card) = &mut a.card {
        card.finish("In the scene".into());
    }
    state.log(
        LogLevel::Ok,
        format!("Assistant built {} ({}).", build.name, build.path),
    );
    Ok(id)
}

/// Takes an unfinished model out of the scene.
fn discard(a: &mut Assistant, state: &mut EditorState, build: &Build) {
    if let Some(id) = a.card.take().and_then(|c| c.id) {
        state.scene.delete_entity_recursive(id);
    }
    if let Some(old) = state
        .scene
        .entities
        .iter_mut()
        .find(|e| Some(e.id) == build.replaces)
    {
        old.visible = true;
    }
}

fn fail(a: &mut Assistant, state: &mut EditorState, build: &Build, reason: String) {
    discard(a, state, build);
    a.note(format!("{}: {}", build.name, first_line(&reason)), true);
    let _ = build.reply.send(Reply::error(reason));
}

/// Moves the view of the user gently, until they take over.
fn fly(a: &mut Assistant, state: &mut EditorState, dt: f32) {
    let Some(goal) = &a.flight else { return };
    if state.right_mouse_down || state.navigation_drag.is_some() || state.is_playing {
        a.flight = None;
        return;
    }
    let camera = &mut state.camera;
    let k = 1.0 - (-5.0 * dt.min(0.1)).exp();
    let turn = (goal.yaw - camera.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
        - std::f32::consts::PI;
    camera.is_2d = false;
    camera.position = camera.position.lerp(goal.position, k);
    camera.yaw += turn * k;
    camera.pitch += (goal.pitch - camera.pitch) * k;
    if camera.position.distance(goal.position) < 0.02 && turn.abs() < 0.002 {
        a.flight = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_models_get_plain_free_names() {
        let root = std::env::temp_dir().join(format!("cairn-ai-names-{}", std::process::id()));
        assert_eq!(new_path(&root, "Post Office!"), "assets/ai/post_office.glb");
        assert_eq!(new_path(&root, "../../ł"), "assets/ai/model.glb");
        std::fs::create_dir_all(root.join("assets/ai")).unwrap();
        std::fs::write(root.join("assets/ai/house.glb"), b"").unwrap();
        assert_eq!(new_path(&root, "House"), "assets/ai/house_2.glb");
        assert_eq!(models(&root), ["assets/ai/house.glb"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn models_stay_in_the_project_and_never_replace_a_file() {
        let base = std::env::temp_dir().join(format!("cairn-ai-store-{}", std::process::id()));
        let (root, outside) = (base.join("project"), base.join("outside"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        store(&root, "assets/ai/a.glb", b"one").unwrap();
        assert!(store(&root, "assets/ai/a.glb", b"two").is_err());
        assert_eq!(std::fs::read(root.join("assets/ai/a.glb")).unwrap(), b"one");
        std::fs::remove_dir_all(root.join("assets")).unwrap();
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&outside, root.join("assets")).is_ok();
        // A junction needs no special rights on Windows.
        #[cfg(windows)]
        let linked = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.join("assets"))
            .arg(&outside)
            .output()
            .is_ok_and(|o| o.status.success());
        assert!(linked);
        assert!(store(&root, "assets/ai/a.glb", b"one").is_err());
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
        #[cfg(windows)]
        std::fs::remove_dir(root.join("assets")).unwrap();
        #[cfg(unix)]
        std::fs::remove_file(root.join("assets")).unwrap();
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_saved_scene_never_contains_an_unfinished_model() {
        let mut scene = Scene::default_demo();
        let old = scene.add_cube("Old house", Vec3::ZERO);
        let preview = scene.add_cube("House", Vec3::ZERO);
        for e in &mut scene.entities {
            e.visible = e.id != old;
        }
        let mut a = Assistant::default();
        assert!(a.settled(&scene).is_none(), "nothing is being made");
        let (reply, _answer) = std::sync::mpsc::channel();
        let parts = serde_json::from_value(json!([{"shape": "box", "size": [1, 1, 1]}])).unwrap();
        a.build = Some(Build {
            work: Work::Forge(Forge::start(parts).unwrap()),
            name: "House".into(),
            path: "assets/ai/house.glb".into(),
            position: Vec3::ZERO,
            turn: 0.0,
            solid: true,
            replaces: Some(old),
            reply,
            last: Instant::now(),
        });
        let mut card = Card::new("House", &forge::STEPS);
        card.id = Some(preview);
        a.card = Some(card);
        let saved = a.settled(&scene).unwrap();
        assert!(saved.entities.iter().all(|e| e.id != preview));
        assert!(saved.entities.iter().any(|e| e.id == old && e.visible));
    }

    #[test]
    fn numbers_from_the_model_are_checked() {
        let args = json!({"a": 1e39, "b": 90.0, "p": [0, 1e39, 0], "q": [1, 2, 3]});
        assert!(angle(&args, "a").is_err() && vec3(&args, "p").is_err());
        assert_eq!(
            (angle(&args, "b").unwrap(), angle(&args, "none").unwrap()),
            (90.0, 0.0)
        );
        assert_eq!(vec3(&args, "q").unwrap(), Vec3::new(1.0, 2.0, 3.0));
    }

    #[test]
    fn a_draft_tells_what_is_planned() {
        let mut draft = Draft {
            tool: "build_model".into(),
            text: String::new(),
        };
        assert_eq!(draft.title(), "Planning a model");
        draft.text = r#"{"name": "Post_Office", "parts": [{"shape": "box"}, {"shape": "pri"#.into();
        assert_eq!(draft.title(), "Planning Post Office: 2 parts");
    }

    #[test]
    fn steps_of_a_card_follow_the_builder() {
        let mut card = Card::new("House", &forge::STEPS);
        card.advance(1, true, 0.2, "roof".into());
        card.advance(2, false, 0.4, "nothing".into());
        card.advance(3, true, 0.5, "1 of 4".into());
        let marks: Vec<_> = card.steps.iter().map(|s| s.1).collect();
        use Mark::*;
        assert_eq!(
            marks,
            [Done, Done, Skipped, Active, Waiting, Waiting, Waiting]
        );
        assert_eq!(card.step(), "Painting");
        card.finish("ok".into());
        assert!(card.steps.iter().all(|s| matches!(s.1, Done | Skipped)));
    }

    #[test]
    fn the_view_fits_an_object_and_can_be_aimed() {
        let camera = view_of(&FlyCamera::default(), Vec3::new(3.0, 1.0, 2.0), 2.0);
        let to = (Vec3::new(3.0, 1.0, 2.0) - camera.position).normalize();
        assert!(to.dot(camera.forward()) > 0.999);
        let mut camera = FlyCamera::default();
        aim(&mut camera, Vec3::new(10.0, 0.0, -4.0));
        let to = (Vec3::new(10.0, 0.0, -4.0) - camera.position).normalize();
        assert!(to.dot(camera.forward()) > 0.999);
    }
}
