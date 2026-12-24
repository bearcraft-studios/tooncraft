use super::*;
use crate::runtime::{Config, EngineKind, compiler_built_in};

/// Each engine built in, as version 2 modules take it.
fn engines() -> Vec<Engine> {
    let kinds = if compiler_built_in() {
        vec![EngineKind::Interpreter, EngineKind::Compiler]
    } else {
        vec![EngineKind::Interpreter]
    };
    kinds
        .into_iter()
        .map(|kind| {
            Engine::new(Config::default().consume_fuel(true).set_max_recursion_depth(abi::MOST_CALLS_DEEP).engine(kind))
        })
        .collect()
}

/// What jobs told their plugins, to wait on.
#[derive(Default)]
struct Told {
    messages: Mutex<Vec<(String, Value)>>,
    came: Condvar,
}

impl JobSink for Told {
    fn post(&self, plugin: &str, message: Value) {
        self.messages.lock().unwrap().push((plugin.to_owned(), message));
        self.came.notify_all();
    }
}

impl Told {
    /// The `job` message job `job` ended with, waited for at most ten seconds.
    fn end_of(&self, job: u64) -> Value {
        let until = Instant::now() + Duration::from_secs(10);
        let mut messages = self.messages.lock().unwrap();
        loop {
            let found = messages.iter().find(|(_, m)| m["type"] == "job" && m["job"] == job);
            if let Some((_, m)) = found {
                return m.clone();
            }
            let left = until.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "job {job} never ended: {messages:?}");
            messages = self.came.wait_timeout(messages, left).unwrap().0;
        }
    }

    fn all(&self) -> Vec<(String, Value)> {
        self.messages.lock().unwrap().clone()
    }
}

/// A version 2 module under `family`'s names whose job runs `body` (an `i32` left on the stack),
/// with `$call` imported and these at fixed places: 0 `jobs.progress`, 32 `{"done":0.5}`, 64
/// `jobs.answer`, 96 `{"result":7}`, 128 `layers.list`, 160 `{"result":"refused"}`, 192
/// `jobs.cancelled`. Without `body`, no job export.
fn module(family: &str, body: Option<&str>) -> Vec<u8> {
    let job = body
        .map_or(String::new(), |body| format!(r#"(func (export "{family}_job") (param i32 i32) (result i32) {body})"#));
    wat::parse_str(format!(
        r#"(module
            (import "{family}@1" "call" (func $call (param i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 0) "jobs.progress")
            (data (i32.const 32) "{{\"done\":0.5}}")
            (data (i32.const 64) "jobs.answer")
            (data (i32.const 96) "{{\"result\":7}}")
            (data (i32.const 128) "layers.list")
            (data (i32.const 160) "{{\"result\":\"refused\"}}")
            (data (i32.const 192) "jobs.cancelled")
            (func (export "{family}_alloc") (param i32) (result i32) (i32.const 1024))
            (func (export "{family}_start") (result i32) (i32.const 0))
            (func (export "{family}_message") (param i32 i32) (result i32) (i32.const 0))
            {job})"#
    ))
    .unwrap()
}

const ANSWERS: &str = "(drop (call $call (i32.const 0) (i32.const 13) (i32.const 32) (i32.const 12)))
    (drop (call $call (i32.const 64) (i32.const 11) (i32.const 96) (i32.const 12)))
    (i32.const 0)";
const SPINS: &str = "(loop $l (br $l)) (i32.const 0)";
const REACHES: &str =
    "(if (i32.lt_s (call $call (i32.const 128) (i32.const 11) (i32.const 0) (i32.const 0)) (i32.const 0))
        (then (drop (call $call (i32.const 64) (i32.const 11) (i32.const 160) (i32.const 20)))))
    (i32.const 0)";

fn jobs_on(engine: &Engine, limits: Limits) -> Arc<Jobs> {
    Arc::new(Jobs::new(engine.clone(), limits))
}

#[test]
fn a_job_runs_on_a_worker_of_its_own_tells_its_progress_and_answers_once() {
    for engine in engines() {
        for family in FAMILIES {
            let jobs = jobs_on(&engine, Limits::default());
            let told = Arc::new(Told::default());
            let code: Arc<[u8]> = module(family, Some(ANSWERS)).into();
            let job = jobs.start("jane.test", "count", json!({ "n": 3 }), code, told.clone()).unwrap();
            let end = told.end_of(job);
            assert_eq!(end["result"], 7, "{family} on {:?}: {end}", engine.kind());
            assert_eq!(end["name"], "count");
            let all = told.all();
            let progress = all.iter().position(|(_, m)| m["type"] == "job_progress").expect("its progress");
            let ended = all.iter().position(|(_, m)| m["type"] == "job").unwrap();
            assert!(progress < ended);
            assert_eq!(all[progress].1["done"], 0.5);
            assert!(all.iter().all(|(plugin, _)| plugin == "jane.test"));
            assert!(jobs.settled("jane.test", Duration::from_secs(5)));
            assert!(jobs.list("jane.test").is_empty());
        }
    }
}

#[test]
fn a_job_reaches_nothing_of_the_app_s() {
    for engine in engines() {
        let jobs = jobs_on(&engine, Limits::default());
        let told = Arc::new(Told::default());
        let job = jobs.start("jane.test", "reach", Value::Null, module("craft", Some(REACHES)).into(), told.clone());
        assert_eq!(told.end_of(job.unwrap())["result"], "refused");
    }
}

#[test]
fn a_job_never_ending_is_cancelled_from_the_interface_within_moments() {
    for engine in engines() {
        let jobs = jobs_on(&engine, Limits::default());
        let told = Arc::new(Told::default());
        let job =
            jobs.start("jane.test", "spin", Value::Null, module("craft", Some(SPINS)).into(), told.clone()).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while !jobs.list("jane.test").first().is_some_and(|j| j.running) {
            assert!(Instant::now() < until, "it never ran");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(50));
        let asked = Instant::now();
        assert!(jobs.cancel("jane.test", job));
        assert!(jobs.list("jane.test")[0].cancelling);
        let end = told.end_of(job);
        let took = asked.elapsed();
        assert_eq!(end["error"], "cancelled", "{end}");
        // the interpreter looks between slices of steps, the compiler at each tick of its clock
        assert!(took < Duration::from_secs(3), "cancelling took {took:?} on {:?}", engine.kind());
        assert!(!jobs.cancel("jane.test", job), "it is gone");
    }
}

#[test]
fn a_job_past_its_time_is_stopped_and_said_too_slow() {
    for engine in engines() {
        let limits = Limits { time: Duration::from_millis(200), ..Limits::default() };
        let jobs = jobs_on(&engine, limits);
        let told = Arc::new(Told::default());
        let job = jobs.start("jane.test", "spin", Value::Null, module("craft", Some(SPINS)).into(), told.clone());
        let end = told.end_of(job.unwrap());
        assert_eq!(end["error"], "too_slow", "{end}");
    }
}

#[test]
fn code_without_jobs_answers_unsupported_and_broken_code_damaged() {
    let jobs = Arc::new(Jobs::default());
    let told = Arc::new(Told::default());
    let job = jobs.start("jane.test", "any", Value::Null, module("craft", None).into(), told.clone()).unwrap();
    assert_eq!(told.end_of(job)["error"], "unsupported");
    let job = jobs.start("jane.test", "any", Value::Null, Arc::from(&b"not a module"[..]), told.clone()).unwrap();
    assert_eq!(told.end_of(job)["error"], "damaged");
    let job = jobs.start("jane.test", "trap", Value::Null, module("craft", Some("unreachable")).into(), told.clone());
    assert_eq!(told.end_of(job.unwrap())["error"], "crashed");
}

#[test]
fn a_plugin_runs_two_at_once_the_rest_wait_and_stopping_cancels_them_all() {
    let jobs = Arc::new(Jobs::default());
    let told = Arc::new(Told::default());
    let code: Arc<[u8]> = module("craft", Some(SPINS)).into();
    let started: Vec<u64> =
        (0..3).map(|_| jobs.start("jane.test", "spin", Value::Null, code.clone(), told.clone()).unwrap()).collect();
    let listed = jobs.list("jane.test");
    assert_eq!(listed.iter().map(|j| j.job).collect::<Vec<_>>(), started);
    assert_eq!(listed.iter().filter(|j| j.running).count(), MOST_RUNNING);
    // another plugin's isn't held up by this one's
    let other = jobs.start("joe.test", "count", Value::Null, module("craft", Some(ANSWERS)).into(), told.clone());
    assert_eq!(told.end_of(other.unwrap())["result"], 7);
    jobs.cancel_all("jane.test");
    assert!(jobs.settled("jane.test", Duration::from_secs(10)), "{:?}", jobs.list("jane.test"));
    // the one waiting went without a word, those running ended cancelled (a job leaves the list just before its end
    // is told: the ends are waited for)
    for &job in &started[..MOST_RUNNING] {
        assert_eq!(told.end_of(job)["error"], "cancelled");
    }
    let ends = told.all().into_iter().filter(|(p, m)| p == "jane.test" && m["type"] == "job").count();
    assert_eq!(ends, MOST_RUNNING);
}

#[test]
fn a_job_s_name_and_input_are_checked_and_waiting_is_capped() {
    let jobs = Arc::new(Jobs::default());
    let told = Arc::new(Told::default());
    let code: Arc<[u8]> = module("craft", Some(SPINS)).into();
    for name in ["", "Count", "1st", "a b", &"x".repeat(41)] {
        let refused = jobs.start("jane.test", name, Value::Null, code.clone(), told.clone());
        assert_eq!(refused.unwrap_err().0, "bad_arguments", "{name:?}");
    }
    let big = Value::String("x".repeat(MOST_INPUT));
    assert_eq!(jobs.start("jane.test", "big", big, code.clone(), told.clone()).unwrap_err().0, "too_big");
    for _ in 0..MOST_RUNNING + MOST_WAITING {
        jobs.start("jane.test", "spin", Value::Null, code.clone(), told.clone()).unwrap();
    }
    assert_eq!(jobs.start("jane.test", "spin", Value::Null, code, told.clone()).unwrap_err().0, "busy");
    jobs.cancel_all("jane.test");
    assert!(jobs.settled("jane.test", Duration::from_secs(10)));
}
