//! Turns Claude Code events into one state for the watch.

use serde_json::value::RawValue;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long you must be away from the keyboard before the watch buzzes.
pub const AWAY: Duration = Duration::from_secs(60);
/// After this time, a finished or failed session goes back to sleep.
const SHOWN: Duration = Duration::from_secs(10 * 60);
/// After this time without an event, a session is considered dead.
const LOST: Duration = Duration::from_secs(60 * 60);
/// With these limits, a packet fits in one Bluetooth write from a Mac (182 bytes).
const MOST_SESSIONS: usize = 6;
const NAME_BYTES: usize = 16;
const VERSION: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Sleeping,
    Done,
    Failed,
    Thinking,
    Working,
    Waiting,
}

impl State {
    fn code(self) -> u8 {
        match self {
            State::Sleeping => 0,
            State::Thinking => 1,
            State::Working => 2,
            State::Waiting => 3,
            State::Done => 4,
            State::Failed => 5,
        }
    }

    /// The most important session comes first on the watch. Thinking and working alternate all the time, so they are equal.
    fn rank(self) -> u8 {
        match self {
            State::Sleeping => 0,
            State::Done => 1,
            State::Failed => 2,
            State::Thinking | State::Working => 3,
            State::Waiting => 4,
        }
    }

    fn name(self) -> &'static str {
        match self {
            State::Sleeping => "sleeping",
            State::Thinking => "thinking",
            State::Working => "working",
            State::Waiting => "waiting",
            State::Done => "done",
            State::Failed => "failed",
        }
    }

    pub fn from_name(name: &str) -> Option<State> {
        [State::Sleeping, State::Thinking, State::Working, State::Waiting, State::Done, State::Failed]
            .into_iter()
            .find(|s| s.name() == name)
    }
}

/// Reads only the fields we need. The others can hold megabytes, or text cut in the middle of an emoji,
/// which is not valid and would lose the whole event.
pub fn read(input: &str) -> serde_json::Result<Value> {
    let all: HashMap<String, &RawValue> = serde_json::from_str(input)?;
    let mut event = json!({});
    for key in ["hook_event_name", "session_id", "cwd", "tool_name", "notification_type", "agent_id"] {
        if let Some(value) = all.get(key) {
            event[key] = serde_json::from_str(value.get())?;
        }
    }
    // Only the type of each task matters, not its text.
    let tasks: Option<Vec<HashMap<String, &RawValue>>> =
        all.get("background_tasks").and_then(|t| serde_json::from_str(t.get()).ok());
    let types = tasks.unwrap_or_default().iter().map(|t| t.get("type").map_or("", |v| v.get().trim_matches('"'))).collect::<Vec<_>>();
    event["background_tasks"] = json!(types.iter().map(|t| json!({ "type": t })).collect::<Vec<_>>());
    Ok(event)
}

/// Keeps only the session, the state and the folder name of a hook event. Prompts and code never leave the hook.
/// `root` is the folder the session started in. `cwd` changes when Claude moves to another folder.
pub fn from_hook(event: &Value, root: Option<&str>) -> Option<Value> {
    let text = |key: &str| event[key].as_str().unwrap_or_default();
    if text("hook_event_name") == "PermissionRequest" {
        // It may be answered without you. The notification tells when it really waits for you.
        return Some(json!({ "session": text("session_id"), "agent": text("agent_id"), "asks": true }));
    }
    let state = match text("hook_event_name") {
        "UserPromptSubmit" => State::Thinking,
        "PreToolUse" if matches!(text("tool_name"), "AskUserQuestion" | "ExitPlanMode") => State::Waiting,
        "PreToolUse" => State::Working,
        "PostToolUse" | "PostToolUseFailure" => State::Thinking,
        "Notification"
            if matches!(text("notification_type"), "permission_prompt" | "elicitation_dialog" | "elicitation_url_dialog") =>
        {
            State::Waiting
        }
        // A subagent will wake the session up again, so it is not finished. A dev server may run for ever.
        "Stop" if event["background_tasks"].as_array().is_some_and(|t| t.iter().any(ends_alone)) => State::Working,
        "Stop" => State::Done,
        "StopFailure" => State::Failed,
        "Interrupt" | "SessionEnd" => State::Sleeping,
        _ => return None,
    };
    let project = root.unwrap_or(text("cwd")).rsplit('/').next().unwrap_or_default();
    let mut message = message(text("session_id"), state, project);
    message["agent"] = json!(text("agent_id"));
    message["notice"] = json!(text("hook_event_name") == "Notification");
    message["starts"] = json!(text("hook_event_name") == "UserPromptSubmit");
    // The end of the "Agent" tool is also the end of a subagent that Claude waited for, so it is left out.
    message["works"] = json!(
        matches!(state, State::Thinking | State::Working)
            && text("hook_event_name") != "UserPromptSubmit"
            && !matches!(text("tool_name"), "Agent" | "Task")
    );
    Some(message)
}

fn ends_alone(task: &Value) -> bool {
    !matches!(task["type"].as_str(), Some("shell" | "monitor"))
}

pub fn message(session: &str, state: State, project: &str) -> Value {
    json!({ "session": session, "state": state.name(), "project": project })
}

/// What one session looks like on the watch.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    state: State,
    project: String,
    started: Instant,
}

/// Everything the watch shows, the most important session first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screen {
    pub buzzes: u8,
    pub lines: Vec<Line>,
}

impl Screen {
    /// Replaces the screen and tells whether the watch needs it. An unsent buzz stays while you are away and a session
    /// still has something for you.
    pub fn update(&mut self, mut new: Screen, idle: Duration) -> bool {
        let changed = new.buzzes > 0 || new.lines != self.lines;
        if idle >= AWAY && new.lines.iter().any(|l| matches!(l.state, State::Waiting | State::Done | State::Failed)) {
            new.buzzes = new.buzzes.max(self.buzzes);
        }
        *self = new;
        changed
    }

    /// False when sessions only moved between thinking and working, which can wait.
    pub fn is_news(&self, last: &Screen) -> bool {
        let same = |(a, b): (&Line, &Line)| {
            a.state.rank() == b.state.rank() && a.project == b.project && a.started == b.started
        };
        self.buzzes > 0 || self.lines.len() != last.lines.len() || !self.lines.iter().zip(&last.lines).all(same)
    }

    /// Version, buzzes, number of sessions, then for each one: state, minutes, name length and name.
    pub fn encode(&self, now: Instant) -> Vec<u8> {
        let mut data = vec![VERSION, self.buzzes, self.lines.len() as u8];
        for line in &self.lines {
            let minutes = (now.duration_since(line.started).as_secs() / 60).min(255) as u8;
            data.extend([line.state.code(), minutes, line.project.len() as u8]);
            data.extend_from_slice(line.project.as_bytes());
        }
        data
    }
}

struct Session {
    state: State,
    project: String,
    /// The last event.
    since: Instant,
    /// The prompt that started the work.
    started: Instant,
    /// The subagent that needs you, or "" for the main conversation. The work of the others cannot end the wait.
    asker: Option<String>,
    /// Buzzes still to send, and when the event happened.
    buzz: Option<(u8, Instant)>,
}

#[derive(Default)]
pub struct Sessions {
    all: HashMap<String, Session>,
}

impl Sessions {
    pub fn apply(&mut self, message: &Value, now: Instant) {
        let id = message["session"].as_str().unwrap_or_default().to_string();
        let agent = message["agent"].as_str().unwrap_or_default();
        if message["asks"] == true {
            if let Some(session) = self.all.get_mut(&id) {
                session.asker = Some(agent.to_string());
            }
            return;
        }
        let Some(state) = message["state"].as_str().and_then(State::from_name) else { return };
        let notice = message["notice"] == true;
        let works = message["works"] == true;
        let other = |asker: &str| notice || (agent != asker && (works || !agent.is_empty()));
        if self.all.get(&id).is_some_and(|s| s.state == State::Waiting && s.asker.as_deref().is_some_and(other)) {
            return;
        }
        let before = self.all.remove(&id);
        // A subagent that reports back also counts as a prompt, so only a prompt after the end starts the time again.
        let ended = before.as_ref().is_some_and(|b| matches!(b.state, State::Done | State::Failed));
        let started = before.as_ref().map(|b| b.started);
        if state == State::Sleeping {
            return;
        }
        let asker = if state == State::Waiting && !notice {
            Some(agent.to_string())
        } else {
            before.as_ref().and_then(|b| b.asker.clone()).filter(|a| notice || a != agent)
        };
        let buzz = match (state, before) {
            (State::Waiting | State::Done | State::Failed, Some(before)) if before.state == state => before.buzz,
            (State::Waiting | State::Failed, _) => Some((2, now)),
            (State::Done, _) => Some((1, now)),
            _ => None,
        };
        let project = message["project"].as_str().unwrap_or_default().to_string();
        let started = started.filter(|_| !(ended && message["starts"] == true)).unwrap_or(now);
        self.all.insert(id, Session { state, project, since: now, started, asker, buzz });
    }

    /// Forgets old sessions.
    pub fn expire(&mut self, now: Instant) {
        self.all.retain(|_, s| {
            let limit = if matches!(s.state, State::Done | State::Failed) { SHOWN } else { LOST };
            now.duration_since(s.since) < limit
        });
    }

    /// Returns the number of buzzes once you are away, and drops the ones for events you have already seen.
    /// With several sessions, the most important event decides.
    pub fn buzzes(&mut self, idle: Duration, now: Instant) -> u8 {
        let mut most = 0;
        for session in self.all.values_mut() {
            let Some((times, since)) = session.buzz else { continue };
            if idle >= AWAY {
                session.buzz = None;
                most = most.max(times);
            } else if now.duration_since(since) > idle + Duration::from_secs(20) {
                // You were at the keyboard well after the event, so you have seen it.
                session.buzz = None;
            }
        }
        most
    }

    pub fn screen(&self, buzzes: u8) -> Screen {
        let mut sessions: Vec<_> = self.all.iter().collect();
        // The name of the session decides between equals, so the order never changes without a reason.
        sessions.sort_by(|(a_id, a), (b_id, b)| {
            b.state.rank().cmp(&a.state.rank()).then(b.started.cmp(&a.started)).then(a_id.cmp(b_id))
        });
        let line = |s: &Session| Line { state: s.state, project: shorten(&s.project).to_string(), started: s.started };
        Screen { buzzes, lines: sessions.into_iter().take(MOST_SESSIONS).map(|(_, s)| line(s)).collect() }
    }
}

fn shorten(name: &str) -> &str {
    let mut end = name.len().min(NAME_BYTES);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: fn(u64) -> Duration = Duration::from_secs;

    fn hook(name: &str, extra: Value) -> Value {
        let mut event = json!({ "hook_event_name": name, "session_id": "a", "cwd": "/home/me/shop", "prompt": "secret" });
        event.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        event
    }

    fn state_of(name: &str, extra: Value) -> Option<String> {
        from_hook(&hook(name, extra), None).map(|m| m["state"].as_str().unwrap().to_string())
    }

    #[test]
    fn hooks_become_states() {
        assert_eq!(state_of("UserPromptSubmit", json!({})).as_deref(), Some("thinking"));
        assert_eq!(state_of("PreToolUse", json!({ "tool_name": "Bash" })).as_deref(), Some("working"));
        assert_eq!(state_of("PreToolUse", json!({ "tool_name": "AskUserQuestion" })).as_deref(), Some("waiting"));
        assert_eq!(state_of("Notification", json!({ "notification_type": "permission_prompt" })).as_deref(), Some("waiting"));
        assert_eq!(state_of("Notification", json!({ "notification_type": "idle_prompt" })), None);
        assert_eq!(state_of("Stop", json!({ "background_tasks": [] })).as_deref(), Some("done"));
        assert_eq!(state_of("Stop", json!({ "background_tasks": [{ "type": "subagent" }] })).as_deref(), Some("working"));
        assert_eq!(state_of("Stop", json!({ "background_tasks": [{ "type": "shell" }] })).as_deref(), Some("done"));
        assert_eq!(state_of("PostToolUseFailure", json!({ "tool_name": "Bash" })).as_deref(), Some("thinking"));
        assert_eq!(state_of("Interrupt", json!({ "reason": "stop" })).as_deref(), Some("sleeping"));
        assert_eq!(state_of("Unknown", json!({})), None);
    }

    #[test]
    fn prompts_stay_on_the_computer() {
        let sent = from_hook(&hook("UserPromptSubmit", json!({})), None).unwrap().to_string();
        assert!(!sent.contains("secret") && !sent.contains("/home") && sent.contains("shop"));
    }

    #[test]
    fn the_name_is_the_folder_the_session_started_in() {
        let event = hook("PreToolUse", json!({ "cwd": "/home/me/shop/api" }));
        assert_eq!(from_hook(&event, Some("/home/me/shop")).unwrap()["project"], "shop");
    }

    #[test]
    fn a_subagent_does_not_hide_a_question() {
        let now = Instant::now();
        let mut s = Sessions::default();
        let mut send = |name: &str, extra: Value| {
            s.apply(&from_hook(&hook(name, extra), None).unwrap(), now);
            s.screen(0).lines[0].state.code()
        };
        assert_eq!(send("PreToolUse", json!({ "tool_name": "AskUserQuestion" })), 3);
        assert_eq!(send("PreToolUse", json!({ "tool_name": "Read", "agent_id": "b" })), 3);
        assert_eq!(send("Notification", json!({ "notification_type": "permission_prompt" })), 3);
        assert_eq!(send("PostToolUse", json!({ "tool_name": "Read", "agent_id": "b" })), 3);
        assert_eq!(send("PostToolUse", json!({ "tool_name": "AskUserQuestion" })), 1);
        assert_eq!(send("Notification", json!({ "notification_type": "permission_prompt" })), 3);
        assert_eq!(send("PostToolUse", json!({ "tool_name": "Bash", "agent_id": "b" })), 1);
    }

    #[test]
    fn a_permission_waits_for_the_agent_that_asked() {
        let now = Instant::now();
        let mut s = Sessions::default();
        let mut send = |name: &str, extra: Value| {
            s.apply(&from_hook(&hook(name, extra), None).unwrap(), now);
            s.screen(0).lines[0].state.code()
        };
        send("PreToolUse", json!({ "tool_name": "Bash", "agent_id": "a" }));
        assert_eq!(send("PermissionRequest", json!({ "tool_name": "Bash", "agent_id": "a" })), 2);
        assert_eq!(send("PostToolUse", json!({ "tool_name": "Read", "agent_id": "b" })), 1);
        assert_eq!(send("Notification", json!({ "notification_type": "permission_prompt" })), 3);
        assert_eq!(send("PreToolUse", json!({ "tool_name": "Read", "agent_id": "b" })), 3);
        assert_eq!(send("PostToolUse", json!({ "tool_name": "Bash", "agent_id": "a" })), 1);
        assert_eq!(send("PreToolUse", json!({ "tool_name": "Read", "agent_id": "b" })), 2);
    }

    #[test]
    fn text_cut_in_an_emoji_does_not_lose_the_event() {
        let input = r#"{"hook_event_name":"Stop","session_id":"a","cwd":"/x/shop","last_assistant_message":"\ud83d",
            "background_tasks":[{"type":"subagent","description":"\ud83d"}]}"#;
        assert_eq!(from_hook(&read(input).unwrap(), None).unwrap()["state"], "working");
        let input = input.replace(r#"{"type":"subagent","description":"\ud83d"}"#, "");
        assert_eq!(from_hook(&read(&input).unwrap(), None).unwrap()["state"], "done");
    }

    #[test]
    fn each_session_has_its_own_buzz() {
        let now = Instant::now();
        let mut s = Sessions::default();
        s.apply(&message("a", State::Waiting, "x"), now);
        s.apply(&message("b", State::Done, "y"), now + S(1));
        assert_eq!(s.buzzes(S(90), now + S(1)), 2);
        assert_eq!(s.buzzes(S(95), now + S(6)), 0);
        s.apply(&message("a", State::Working, "x"), now + S(10));
        s.apply(&message("a", State::Waiting, "x"), now + S(20));
        s.apply(&message("a", State::Working, "x"), now + S(22));
        assert_eq!(s.buzzes(S(90), now + S(90)), 0);
    }

    #[test]
    fn the_most_important_session_is_shown() {
        let now = Instant::now();
        let mut s = Sessions::default();
        s.apply(&message("a", State::Working, "one"), now);
        s.apply(&message("b", State::Waiting, "two"), now);
        s.apply(&message("c", State::Done, "three"), now);
        let names = |s: &Sessions| s.screen(0).lines.iter().map(|l| l.project.clone()).collect::<Vec<_>>();
        assert_eq!(names(&s), ["two", "one", "three"]);
        s.apply(&message("b", State::Sleeping, "two"), now);
        assert_eq!(names(&s), ["one", "three"]);
    }

    #[test]
    fn two_busy_sessions_keep_their_order() {
        let now = Instant::now();
        let mut s = Sessions::default();
        s.apply(&message("a", State::Working, "one"), now);
        s.apply(&message("b", State::Working, "two"), now + S(1));
        let before = s.screen(0);
        s.apply(&message("a", State::Thinking, "one"), now + S(5));
        s.apply(&message("a", State::Working, "one"), now + S(6));
        assert_eq!(s.screen(0), before);
    }

    #[test]
    fn the_packet_holds_every_session() {
        let now = Instant::now();
        let mut s = Sessions::default();
        s.apply(&message("a", State::Working, "api"), now);
        s.apply(&message("b", State::Waiting, "shop"), now);
        assert_eq!(s.screen(2).encode(now + S(130)), b"\x02\x02\x02\x03\x02\x04shop\x02\x02\x03api");
        for i in 0..20 {
            s.apply(&message(&i.to_string(), State::Working, "a-very-long-project-name"), now);
        }
        let packet = s.screen(0).encode(now + S(100_000));
        assert_eq!(packet[2], 6);
        assert!(packet.len() <= 182);
    }

    #[test]
    fn the_time_starts_at_your_prompt() {
        let now = Instant::now();
        let mut s = Sessions::default();
        let mut at = |name: &str, seconds: u64| {
            s.apply(&from_hook(&hook(name, json!({ "tool_name": "Bash" })), None).unwrap(), now + S(seconds));
            s.screen(0).encode(now + S(seconds))[4]
        };
        assert_eq!(at("UserPromptSubmit", 0), 0);
        assert_eq!(at("PreToolUse", 300), 5);
        assert_eq!(at("UserPromptSubmit", 600), 10);
        assert_eq!(at("Stop", 660), 11);
        assert_eq!(at("UserPromptSubmit", 900), 0);
    }

    #[test]
    fn the_main_conversation_does_not_hide_the_question_of_a_subagent() {
        let now = Instant::now();
        let mut s = Sessions::default();
        let mut send = |name: &str, extra: Value| {
            s.apply(&from_hook(&hook(name, extra), None).unwrap(), now);
            s.screen(0).lines[0].state.code()
        };
        let ask = json!({ "tool_name": "Bash", "agent_id": "b" });
        send("PreToolUse", ask.clone());
        send("PermissionRequest", ask.clone());
        assert_eq!(send("Notification", json!({ "notification_type": "permission_prompt" })), 3);
        assert_eq!(send("PreToolUse", json!({ "tool_name": "Read" })), 3);
        assert_eq!(send("PostToolUse", json!({ "tool_name": "Read" })), 3);
        assert_eq!(send("Stop", json!({ "background_tasks": [{ "type": "subagent" }] })), 3);
        assert_eq!(send("PostToolUse", ask.clone()), 1);
        send("PermissionRequest", ask);
        assert_eq!(send("Notification", json!({ "notification_type": "permission_prompt" })), 3);
        assert_eq!(send("PostToolUse", json!({ "tool_name": "Agent" })), 1);
    }

    #[test]
    fn it_buzzes_once_when_you_are_away() {
        let now = Instant::now();
        let mut s = Sessions::default();
        s.apply(&message("a", State::Done, "x"), now);
        assert_eq!(s.buzzes(S(90), now), 1);
        assert_eq!(s.buzzes(S(95), now + S(5)), 0);
    }

    #[test]
    fn an_unsent_buzz_survives_the_next_screen() {
        let now = Instant::now();
        let mut s = Sessions::default();
        s.apply(&message("a", State::Waiting, "x"), now);
        s.apply(&message("b", State::Working, "y"), now);
        let mut screen = Screen::default();
        assert!(screen.update(s.screen(2), S(90)));
        s.apply(&message("b", State::Thinking, "y"), now);
        assert!(screen.update(s.screen(0), S(91)));
        assert_eq!(screen.buzzes, 2);
        assert!(!screen.update(s.screen(0), S(1)));
        assert_eq!(screen.buzzes, 0);
        screen.update(s.screen(2), S(90));
        s.apply(&message("a", State::Working, "x"), now);
        screen.update(s.screen(0), S(91));
        assert_eq!(screen.buzzes, 0);
    }

    #[test]
    fn thinking_and_working_are_not_news() {
        let now = Instant::now();
        let mut s = Sessions::default();
        s.apply(&message("a", State::Working, "x"), now);
        let last = s.screen(0);
        s.apply(&message("a", State::Thinking, "x"), now);
        assert!(!s.screen(0).is_news(&last) && s.screen(0) != last);
        assert!(s.screen(1).is_news(&last));
        s.apply(&message("a", State::Done, "x"), now);
        assert!(s.screen(0).is_news(&last));
    }

    #[test]
    fn it_waits_until_you_leave() {
        let now = Instant::now();
        let mut s = Sessions::default();
        s.apply(&message("a", State::Waiting, "x"), now);
        assert_eq!(s.buzzes(S(5), now), 0);
        assert_eq!(s.buzzes(S(61), now + S(56)), 2);
    }

    #[test]
    fn a_failure_buzzes_twice() {
        let now = Instant::now();
        let mut s = Sessions::default();
        s.apply(&message("a", State::Failed, "x"), now);
        let mut screen = Screen::default();
        let buzzes = s.buzzes(S(90), now);
        assert!(screen.update(s.screen(buzzes), S(90)));
        // Still unsent: the next screen must keep it.
        let buzzes = s.buzzes(S(91), now + S(1));
        screen.update(s.screen(buzzes), S(91));
        assert_eq!((buzzes, screen.buzzes), (0, 2));
    }

    #[test]
    fn it_stays_silent_when_you_have_seen_it() {
        let now = Instant::now();
        let mut s = Sessions::default();
        s.apply(&message("a", State::Done, "x"), now);
        assert_eq!(s.buzzes(S(1), now + S(30)), 0);
        assert_eq!(s.buzzes(S(70), now + S(100)), 0);
    }

    #[test]
    fn it_stays_silent_when_work_starts_again() {
        let now = Instant::now();
        let mut s = Sessions::default();
        s.apply(&message("a", State::Waiting, "x"), now);
        s.apply(&message("a", State::Working, "x"), now + S(2));
        assert_eq!(s.buzzes(S(90), now + S(3)), 0);
    }

    #[test]
    fn finished_sessions_fall_asleep() {
        let now = Instant::now();
        let mut s = Sessions::default();
        s.apply(&message("a", State::Done, "x"), now);
        s.expire(now + S(601));
        assert_eq!(s.screen(0).encode(now), [2, 0, 0]);
    }

    #[test]
    fn long_names_fit_without_cutting_a_character() {
        let mut s = Sessions::default();
        s.apply(&message("a", State::Working, "abcdefghijklmnoé-long"), Instant::now());
        assert_eq!(s.screen(0).lines[0].project, "abcdefghijklmno");
    }
}
