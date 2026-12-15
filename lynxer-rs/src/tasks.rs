//! Cooperative native-thread and async builtins ported from
//! `lynxer/builtins.cpp`.
//!
//! The C++ interpreter serialises every callback with an interpreter lock: a
//! worker runs only while the starter is blocked in a join or `await`. This
//! module reproduces that observable model with deferred tasks, plus real
//! `poll`, timer and pipe-based wakeup primitives for the async polling API.

use std::cell::RefCell;
use std::collections::HashMap;
#[cfg(unix)]
use std::rc::Rc;
#[cfg(unix)]
use std::time::{Duration, Instant};

use crate::error::Diagnostic;
use crate::value::Value;

#[derive(Clone, Copy, PartialEq)]
pub enum TaskKind {
    Native,
    Async,
}

struct Task {
    kind: TaskKind,
    function: Value,
    arguments: Vec<Value>,
    status: String,
    alive: bool,
    detached: bool,
    result: Option<Value>,
}

#[cfg(unix)]
struct Registration {
    fd: libc::c_int,
    mask: libc::c_short,
    events: String,
    token: String,
}

#[cfg(unix)]
#[derive(Clone)]
struct Timer {
    deadline: Instant,
    repeat: Duration,
    token: String,
}

#[cfg(unix)]
struct Wakeup {
    poll: i64,
    read: libc::c_int,
    write: libc::c_int,
    token: String,
}

#[cfg(unix)]
struct Poll {
    registrations: HashMap<libc::c_int, Registration>,
    timers: Vec<i64>,
    wakeups: Vec<i64>,
}

thread_local! {
    static TASKS: RefCell<HashMap<i64, Task>> = RefCell::new(HashMap::new());
}

#[cfg(unix)]
thread_local! {
    static POLLS: RefCell<HashMap<i64, Poll>> = RefCell::new(HashMap::new());
    static TIMERS: RefCell<HashMap<i64, Timer>> = RefCell::new(HashMap::new());
    static WAKEUPS: RefCell<HashMap<i64, Wakeup>> = RefCell::new(HashMap::new());
}

fn fail(message: impl Into<String>, line: i32, column: i32) -> Diagnostic {
    Diagnostic::new(message, line, column)
}

#[cfg(unix)]
fn as_str(value: &Value) -> Option<&str> {
    match value {
        Value::Str(text) | Value::Char(text) => Some(text),
        _ => None,
    }
}

fn as_int(value: &Value) -> Option<i64> {
    match value {
        Value::Int(number) => Some(*number),
        Value::UInt64(number) if *number <= i64::MAX as u64 => Some(*number as i64),
        _ => None,
    }
}

fn next_handle(kind: TaskKind) -> i64 {
    TASKS.with(|tasks| {
        let tasks = tasks.borrow();
        let base = match kind {
            TaskKind::Native => 1_000_000,
            TaskKind::Async => 2_000_000,
        };
        let mut handle = base;
        while tasks.contains_key(&handle) {
            handle += 1;
        }
        handle
    })
}

#[cfg(unix)]
fn next_async_handle() -> i64 {
    let mut handle = 3_000_000i64;
    POLLS.with(|polls| {
        while polls.borrow().contains_key(&handle) {
            handle += 1;
        }
    });
    TIMERS.with(|timers| {
        while timers.borrow().contains_key(&handle) {
            handle += 1;
        }
    });
    WAKEUPS.with(|wakeups| {
        while wakeups.borrow().contains_key(&handle) {
            handle += 1;
        }
    });
    handle
}

/// Register a deferred task and return its handle.
pub fn start(kind: TaskKind, function: Value, arguments: Vec<Value>, detached: bool) -> i64 {
    let handle = next_handle(kind);
    TASKS.with(|tasks| {
        tasks.borrow_mut().insert(
            handle,
            Task {
                kind,
                function,
                arguments,
                status: "running".to_string(),
                alive: true,
                detached,
                result: None,
            },
        );
    });
    handle
}

pub fn is_task(handle: i64, kind: TaskKind) -> bool {
    TASKS.with(|tasks| {
        tasks
            .borrow()
            .get(&handle)
            .is_some_and(|task| task.kind == kind)
    })
}

pub fn require_native_handle(
    handle_value: &Value,
    line: i32,
    column: i32,
) -> Result<i64, Diagnostic> {
    require_task(handle_value, "nativeThreadJoin", line, column)
}

pub fn is_detached(handle: i64) -> bool {
    TASKS.with(|tasks| {
        tasks
            .borrow()
            .get(&handle)
            .is_some_and(|task| task.detached)
    })
}

pub fn native_handles() -> Vec<i64> {
    TASKS.with(|tasks| {
        tasks
            .borrow()
            .iter()
            .filter(|(_, task)| task.kind == TaskKind::Native)
            .map(|(handle, _)| *handle)
            .collect()
    })
}

fn require_task(
    handle_value: &Value,
    operation: &str,
    line: i32,
    column: i32,
) -> Result<i64, Diagnostic> {
    let Some(handle) = as_int(handle_value) else {
        return Err(fail(
            format!("{operation}(handle) expects a thread handle"),
            line,
            column,
        ));
    };
    if handle == 0 {
        return Err(fail("invalid native thread handle", line, column));
    }
    let found = TASKS.with(|tasks| tasks.borrow().contains_key(&handle));
    if !found {
        return Err(fail(
            "unknown or already released native thread",
            line,
            column,
        ));
    }
    Ok(handle)
}

fn status(
    handle_value: &Value,
    operation: &str,
    line: i32,
    column: i32,
) -> Result<(bool, String), Diagnostic> {
    let handle = require_task(handle_value, operation, line, column)?;
    Ok(TASKS.with(|tasks| {
        let tasks = tasks.borrow();
        let task = tasks.get(&handle).expect("validated task handle");
        (task.alive, task.status.clone())
    }))
}

pub fn thread_alive(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let (alive, _) = status(&args[0], "nativeThreadIsAlive", line, column)?;
    Ok(Value::Bool(alive))
}

pub fn thread_status(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let (_, status) = status(&args[0], "nativeThreadStatus", line, column)?;
    Ok(Value::Str(status))
}

pub fn thread_detach(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let handle = require_task(&args[0], "nativeThreadDetach", line, column)?;
    TASKS.with(|tasks| {
        let mut tasks = tasks.borrow_mut();
        let task = tasks.get_mut(&handle).expect("validated task handle");
        if task.detached {
            return Err(fail("native thread is already detached", line, column));
        }
        task.detached = true;
        Ok(Value::Int(0))
    })
}

/// Outcome of a task that has already run, if it is no longer running.
pub fn task_outcome(handle: i64) -> Option<(String, Option<Value>)> {
    TASKS.with(|tasks| {
        tasks.borrow().get(&handle).and_then(|task| {
            if task.alive {
                None
            } else {
                Some((task.status.clone(), task.result.clone()))
            }
        })
    })
}

/// Clone a task's callable plus arguments without releasing its handle.
pub fn task_parts(handle: i64) -> Option<(Value, Vec<Value>, TaskKind)> {
    TASKS.with(|tasks| {
        tasks
            .borrow()
            .get(&handle)
            .map(|task| (task.function.clone(), task.arguments.clone(), task.kind))
    })
}

/// Release a handle once a native thread has been joined.
pub fn remove_task(handle: i64) {
    TASKS.with(|tasks| tasks.borrow_mut().remove(&handle));
}

/// Record the outcome of a task that has finished executing.
pub fn finish_task(handle: i64, result: Option<Value>, error: Option<String>) {
    TASKS.with(|tasks| {
        let mut tasks = tasks.borrow_mut();
        let Some(task) = tasks.get_mut(&handle) else {
            return;
        };
        task.alive = false;
        task.result = result;
        task.status = error.unwrap_or_else(|| "completed".to_string());
    });
}

#[cfg(unix)]
fn resource_fd(
    value: &Value,
    operation: &str,
    line: i32,
    column: i32,
) -> Result<libc::c_int, Diagnostic> {
    if let Some(fd) = crate::filesystem::resource_fd(value) {
        return Ok(fd);
    }
    if let Some(fd) = crate::network::resource_fd(value) {
        return Ok(fd);
    }
    Err(fail(
        format!("{operation}() expects a file or socket resource"),
        line,
        column,
    ))
}

#[cfg(unix)]
fn events_mask(
    value: &Value,
    operation: &str,
    line: i32,
    column: i32,
) -> Result<(libc::c_short, String), Diagnostic> {
    let Some(text) = as_str(value) else {
        return Err(fail(
            format!("{operation}() events must be read, write, or readwrite"),
            line,
            column,
        ));
    };
    match text.to_lowercase().as_str() {
        "read" => Ok((libc::POLLIN, "read".to_string())),
        "write" => Ok((libc::POLLOUT, "write".to_string())),
        "readwrite" => Ok((libc::POLLIN | libc::POLLOUT, "readwrite".to_string())),
        _ => Err(fail(
            format!("{operation}() events must be read, write, or readwrite"),
            line,
            column,
        )),
    }
}

#[cfg(unix)]
fn require_poll(value: &Value, operation: &str, line: i32, column: i32) -> Result<i64, Diagnostic> {
    let Some(handle) = as_int(value) else {
        return Err(fail(
            format!("{operation}() expects a poll handle"),
            line,
            column,
        ));
    };
    let found = POLLS.with(|polls| polls.borrow().contains_key(&handle));
    if !found {
        return Err(fail(
            format!("{operation}() received an unknown poll handle"),
            line,
            column,
        ));
    }
    Ok(handle)
}

#[cfg(unix)]
fn json_event(kind: &str, token: &str, fd: i32, events: &str) -> String {
    let escaped = token.replace('\\', "\\\\").replace('"', "\\\"");
    let mut result = format!("{{\"kind\":\"{kind}\",\"token\":\"{escaped}\"");
    if fd >= 0 {
        result.push_str(&format!(",\"fd\":{fd}"));
    }
    if !events.is_empty() {
        let pieces: Vec<String> = events
            .split('|')
            .map(|event| format!("\"{event}\""))
            .collect();
        result.push_str(&format!(",\"events\":[{}]", pieces.join(",")));
    }
    result.push('}');
    result
}

/// Wait for poll events and return them as JSON strings.
#[cfg(unix)]
pub fn wait_values(
    handle: i64,
    timeout_ms: i64,
    maximum: i64,
    line: i32,
    column: i32,
) -> Result<Value, Diagnostic> {
    if maximum <= 0 {
        return Err(fail(
            "asyncPollWait max_events must be positive",
            line,
            column,
        ));
    }
    let mut wait_ms = if timeout_ms < 0 {
        -1i32
    } else {
        timeout_ms.min(i32::MAX as i64) as i32
    };
    let (registrations, wakeup_fds, timer_handles) = POLLS.with(|polls| {
        let polls = polls.borrow();
        let Some(poll) = polls.get(&handle) else {
            return (Vec::new(), Vec::new(), Vec::new());
        };
        let registrations: Vec<(libc::c_int, Registration)> = poll
            .registrations
            .iter()
            .map(|(fd, registration)| {
                (
                    *fd,
                    Registration {
                        fd: registration.fd,
                        mask: registration.mask,
                        events: registration.events.clone(),
                        token: registration.token.clone(),
                    },
                )
            })
            .collect();
        let wakeup_fds: Vec<(libc::c_int, String)> = poll
            .wakeups
            .iter()
            .filter_map(|wakeup| {
                WAKEUPS.with(|wakeups| {
                    wakeups
                        .borrow()
                        .get(wakeup)
                        .map(|entry| (entry.read, entry.token.clone()))
                })
            })
            .collect();
        (registrations, wakeup_fds, poll.timers.clone())
    });
    let now = Instant::now();
    for timer in &timer_handles {
        let Some(entry) = TIMERS.with(|timers| timers.borrow().get(timer).cloned()) else {
            continue;
        };
        if entry.deadline <= now {
            wait_ms = 0;
        } else {
            let remaining = entry
                .deadline
                .duration_since(now)
                .as_millis()
                .min(i32::MAX as u128) as i32
                + 1;
            wait_ms = if wait_ms < 0 {
                remaining
            } else {
                wait_ms.min(remaining)
            };
        }
    }
    let mut descriptors: Vec<libc::pollfd> = Vec::new();
    for (_, registration) in &registrations {
        descriptors.push(libc::pollfd {
            fd: registration.fd,
            events: registration.mask,
            revents: 0,
        });
    }
    let wakeup_start = descriptors.len();
    for (fd, _) in &wakeup_fds {
        descriptors.push(libc::pollfd {
            fd: *fd,
            events: libc::POLLIN,
            revents: 0,
        });
    }
    if !descriptors.is_empty() {
        let status = unsafe {
            libc::poll(
                descriptors.as_mut_ptr(),
                descriptors.len() as libc::nfds_t,
                wait_ms,
            )
        };
        if status < 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::EINTR) {
                let code = error.raw_os_error().unwrap_or(0);
                let text = error
                    .to_string()
                    .strip_suffix(&format!(" (os error {code})"))
                    .unwrap_or("")
                    .to_string();
                return Err(fail(
                    format!("asyncPollWait() failed: [{code}] {text}"),
                    line,
                    column,
                ));
            }
        }
    } else if wait_ms > 0 {
        std::thread::sleep(Duration::from_millis(wait_ms as u64));
    }
    let mut events = Vec::new();
    for (index, descriptor) in descriptors.iter().enumerate() {
        if events.len() as i64 >= maximum {
            break;
        }
        if descriptor.revents == 0 {
            continue;
        }
        if index >= wakeup_start {
            let (_, token) = &wakeup_fds[index - wakeup_start];
            let mut buffer = [0u8; 64];
            unsafe {
                let _ = libc::read(
                    descriptor.fd,
                    buffer.as_mut_ptr() as *mut libc::c_void,
                    buffer.len(),
                );
            }
            events.push(json_event("wakeup", token, -1, ""));
            continue;
        }
        let (_, registration) = &registrations[index];
        let mut ready = Vec::new();
        if descriptor.revents & libc::POLLIN != 0 {
            ready.push("read");
        }
        if descriptor.revents & libc::POLLOUT != 0 {
            ready.push("write");
        }
        events.push(json_event(
            "io",
            &registration.token,
            registration.fd,
            &ready.join("|"),
        ));
    }
    let after = Instant::now();
    for timer in timer_handles {
        if events.len() as i64 >= maximum {
            break;
        }
        let Some(mut entry) = TIMERS.with(|timers| timers.borrow().get(&timer).cloned()) else {
            continue;
        };
        if after < entry.deadline {
            continue;
        }
        events.push(json_event("timer", &entry.token, -1, ""));
        entry.deadline = if entry.repeat.as_millis() > 0 {
            after + entry.repeat
        } else {
            after + Duration::from_secs(365 * 24 * 3600)
        };
        let _ = &entry;
        TIMERS.with(|timers| timers.borrow_mut().insert(timer, entry.clone()));
    }
    Ok(Value::List(Rc::new(
        events.into_iter().map(Value::Str).collect(),
    )))
}

#[cfg(unix)]
fn poll_create(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if !args.is_empty() {
        return Err(fail("asyncPollCreate() expects no arguments", line, column));
    }
    let handle = next_async_handle();
    POLLS.with(|polls| {
        polls.borrow_mut().insert(
            handle,
            Poll {
                registrations: HashMap::new(),
                timers: Vec::new(),
                wakeups: Vec::new(),
            },
        )
    });
    Ok(Value::Int(handle))
}

#[cfg(unix)]
fn poll_register(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    const USAGE: &str = "asyncPollRegister(poll, resource, events, token) expects four arguments";
    if args.len() != 4 || as_str(&args[3]).is_none() {
        return Err(fail(USAGE, line, column));
    }
    let handle = require_poll(&args[0], "asyncPollRegister", line, column)?;
    let fd = resource_fd(&args[1], "asyncPollRegister", line, column)?;
    let (mask, events) = events_mask(&args[2], "asyncPollRegister", line, column)?;
    POLLS.with(|polls| {
        let mut polls = polls.borrow_mut();
        let poll = polls.get_mut(&handle).expect("validated poll handle");
        if poll.registrations.contains_key(&fd) {
            return Err(fail(
                "asyncPollRegister() resource is already registered",
                line,
                column,
            ));
        }
        poll.registrations.insert(
            fd,
            Registration {
                fd,
                mask,
                events,
                token: as_str(&args[3]).unwrap().to_string(),
            },
        );
        Ok(Value::Int(0))
    })
}

#[cfg(unix)]
fn poll_modify(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    const USAGE: &str = "asyncPollModify(poll, resource, events, token) expects four arguments";
    if args.len() != 4 || as_str(&args[3]).is_none() {
        return Err(fail(USAGE, line, column));
    }
    let handle = require_poll(&args[0], "asyncPollModify", line, column)?;
    let fd = resource_fd(&args[1], "asyncPollModify", line, column)?;
    let (mask, events) = events_mask(&args[2], "asyncPollModify", line, column)?;
    POLLS.with(|polls| {
        let mut polls = polls.borrow_mut();
        let poll = polls.get_mut(&handle).expect("validated poll handle");
        let Some(registration) = poll.registrations.get_mut(&fd) else {
            return Err(fail(
                "asyncPollModify() resource is not registered",
                line,
                column,
            ));
        };
        *registration = Registration {
            fd,
            mask,
            events,
            token: as_str(&args[3]).unwrap().to_string(),
        };
        Ok(Value::Int(0))
    })
}

#[cfg(unix)]
fn poll_remove(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 {
        return Err(fail(
            "asyncPollRemove(poll, resource) expects two arguments",
            line,
            column,
        ));
    }
    let handle = require_poll(&args[0], "asyncPollRemove", line, column)?;
    let fd = resource_fd(&args[1], "asyncPollRemove", line, column)?;
    POLLS.with(|polls| {
        let mut polls = polls.borrow_mut();
        let poll = polls.get_mut(&handle).expect("validated poll handle");
        if poll.registrations.remove(&fd).is_none() {
            return Err(fail(
                "asyncPollRemove() resource is not registered",
                line,
                column,
            ));
        }
        Ok(Value::Int(0))
    })
}

#[cfg(unix)]
fn poll_wait(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if !(1..=3).contains(&args.len()) {
        return Err(fail(
            "asyncPollWait(poll, timeout_ms?, max_events?) expects one to three arguments",
            line,
            column,
        ));
    }
    let handle = require_poll(&args[0], "asyncPollWait", line, column)?;
    let timeout = if args.len() > 1 {
        as_int(&args[1])
            .ok_or_else(|| fail("asyncPollWait() timeout must be an integer", line, column))?
    } else {
        -1
    };
    let maximum = if args.len() > 2 {
        as_int(&args[2]).ok_or_else(|| {
            fail(
                "asyncPollWait() max_events must be an integer",
                line,
                column,
            )
        })?
    } else {
        64
    };
    wait_values(handle, timeout, maximum, line, column)
}

#[cfg(unix)]
fn poll_close(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "asyncPollClose(poll) expects one poll handle",
            line,
            column,
        ));
    }
    let handle = require_poll(&args[0], "asyncPollClose", line, column)?;
    let poll = POLLS.with(|polls| polls.borrow_mut().remove(&handle));
    if let Some(poll) = poll {
        for wakeup in poll.wakeups {
            if let Some(entry) = WAKEUPS.with(|wakeups| wakeups.borrow_mut().remove(&wakeup)) {
                unsafe {
                    libc::close(entry.read);
                    libc::close(entry.write);
                }
            }
        }
        for timer in poll.timers {
            TIMERS.with(|timers| timers.borrow_mut().remove(&timer));
        }
    }
    Ok(Value::Int(0))
}

#[cfg(unix)]
fn timer_create(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    const USAGE: &str =
        "asyncTimerCreate(poll, milliseconds, token, repeat_ms?) expects three or four arguments";
    if !(3..=4).contains(&args.len()) || as_str(&args[2]).is_none() {
        return Err(fail(USAGE, line, column));
    }
    let delay = as_int(&args[1]).ok_or_else(|| fail(USAGE, line, column))?;
    let repeat = if args.len() == 4 {
        as_int(&args[3]).ok_or_else(|| fail(USAGE, line, column))?
    } else {
        0
    };
    if delay < 0 || repeat < 0 {
        return Err(fail(
            "asyncTimerCreate milliseconds must be nonnegative",
            line,
            column,
        ));
    }
    let handle = require_poll(&args[0], "asyncTimerCreate", line, column)?;
    let timer_handle = next_async_handle();
    TIMERS.with(|timers| {
        timers.borrow_mut().insert(
            timer_handle,
            Timer {
                deadline: Instant::now() + Duration::from_millis(delay as u64),
                repeat: Duration::from_millis(repeat as u64),
                token: as_str(&args[2]).unwrap().to_string(),
            },
        )
    });
    POLLS.with(|polls| {
        polls
            .borrow_mut()
            .get_mut(&handle)
            .unwrap()
            .timers
            .push(timer_handle)
    });
    Ok(Value::Int(timer_handle))
}

#[cfg(unix)]
fn timer_cancel(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "asyncTimerCancel(timer) expects a valid timer handle",
            line,
            column,
        ));
    }
    let Some(handle) = as_int(&args[0]) else {
        return Err(fail(
            "asyncTimerCancel() received an unknown or cancelled timer",
            line,
            column,
        ));
    };
    let removed = TIMERS.with(|timers| timers.borrow_mut().remove(&handle));
    let Some(timer) = removed else {
        return Err(fail(
            "asyncTimerCancel() received an unknown or cancelled timer",
            line,
            column,
        ));
    };
    let _ = timer;
    POLLS.with(|polls| {
        for poll in polls.borrow_mut().values_mut() {
            poll.timers.retain(|entry| *entry != handle);
        }
    });
    Ok(Value::Int(0))
}

#[cfg(unix)]
fn wakeup_create(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || as_str(&args[1]).is_none() {
        return Err(fail(
            "asyncWakeupCreate(poll, token) expects a poll and string token",
            line,
            column,
        ));
    }
    let handle = require_poll(&args[0], "asyncWakeupCreate", line, column)?;
    let mut descriptors = [0i32; 2];
    if unsafe { libc::pipe(descriptors.as_mut_ptr()) } != 0 {
        let error = std::io::Error::last_os_error();
        let code = error.raw_os_error().unwrap_or(0);
        return Err(fail(
            format!(
                "asyncWakeupCreate() failed: [{code}] {}",
                error
                    .to_string()
                    .strip_suffix(&format!(" (os error {code})"))
                    .unwrap_or("")
            ),
            line,
            column,
        ));
    }
    let wakeup_handle = next_async_handle();
    WAKEUPS.with(|wakeups| {
        wakeups.borrow_mut().insert(
            wakeup_handle,
            Wakeup {
                poll: handle,
                read: descriptors[0],
                write: descriptors[1],
                token: as_str(&args[1]).unwrap().to_string(),
            },
        )
    });
    POLLS.with(|polls| {
        polls
            .borrow_mut()
            .get_mut(&handle)
            .unwrap()
            .wakeups
            .push(wakeup_handle)
    });
    Ok(Value::Int(wakeup_handle))
}

#[cfg(unix)]
fn wakeup_signal(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "asyncWakeupSignal(wakeup) expects one wakeup handle",
            line,
            column,
        ));
    }
    let Some(handle) = as_int(&args[0]) else {
        return Err(fail(
            "asyncWakeupSignal() received an unknown wakeup handle",
            line,
            column,
        ));
    };
    let write_fd = WAKEUPS.with(|wakeups| wakeups.borrow().get(&handle).map(|entry| entry.write));
    let Some(write_fd) = write_fd else {
        return Err(fail(
            "asyncWakeupSignal() received an unknown wakeup handle",
            line,
            column,
        ));
    };
    let byte = [1u8];
    if unsafe { libc::write(write_fd, byte.as_ptr() as *const libc::c_void, 1) } < 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::EAGAIN) {
            let code = error.raw_os_error().unwrap_or(0);
            return Err(fail(
                format!(
                    "asyncWakeupSignal() failed: [{code}] {}",
                    error
                        .to_string()
                        .strip_suffix(&format!(" (os error {code})"))
                        .unwrap_or("")
                ),
                line,
                column,
            ));
        }
    }
    Ok(Value::Int(0))
}

#[cfg(unix)]
fn wakeup_close(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "asyncWakeupClose(wakeup) expects one wakeup handle",
            line,
            column,
        ));
    }
    let Some(handle) = as_int(&args[0]) else {
        return Err(fail(
            "asyncWakeupClose() received an unknown wakeup handle",
            line,
            column,
        ));
    };
    let entry = WAKEUPS.with(|wakeups| wakeups.borrow_mut().remove(&handle));
    let Some(entry) = entry else {
        return Err(fail(
            "asyncWakeupClose() received an unknown wakeup handle",
            line,
            column,
        ));
    };
    unsafe {
        libc::close(entry.read);
        libc::close(entry.write);
    }
    POLLS.with(|polls| {
        if let Some(poll) = polls.borrow_mut().get_mut(&entry.poll) {
            poll.wakeups.retain(|wakeup| *wakeup != handle);
        }
    });
    Ok(Value::Int(0))
}

/// Dispatch non-callback task builtins, returning `None` for other names.
pub fn call(
    name: &str,
    args: &[Value],
    line: i32,
    column: i32,
) -> Result<Option<Value>, Diagnostic> {
    // The async polling primitives are built on `poll(2)` and pipes. The C++
    // reference lists them as unsupported on non-POSIX hosts; keep that
    // behaviour instead of silently returning a different result.
    #[cfg(not(unix))]
    if matches!(
        name,
        "asyncPollCreate"
            | "asyncPollRegister"
            | "asyncPollModify"
            | "asyncPollRemove"
            | "asyncPollWait"
            | "asyncPollClose"
            | "asyncTimerCreate"
            | "asyncTimerCancel"
            | "asyncWakeupCreate"
            | "asyncWakeupSignal"
            | "asyncWakeupClose"
    ) {
        return Err(fail(
            format!("{name}() is not supported in Lynxer yet"),
            line,
            column,
        ));
    }
    let value = match name {
        "nativeThreadIsAlive" => thread_alive(args, line, column)?,
        "nativeThreadStatus" => thread_status(args, line, column)?,
        "nativeThreadDetach" => thread_detach(args, line, column)?,
        #[cfg(unix)]
        "asyncPollCreate" => poll_create(args, line, column)?,
        #[cfg(unix)]
        "asyncPollRegister" => poll_register(args, line, column)?,
        #[cfg(unix)]
        "asyncPollModify" => poll_modify(args, line, column)?,
        #[cfg(unix)]
        "asyncPollRemove" => poll_remove(args, line, column)?,
        #[cfg(unix)]
        "asyncPollWait" => poll_wait(args, line, column)?,
        #[cfg(unix)]
        "asyncPollClose" => poll_close(args, line, column)?,
        #[cfg(unix)]
        "asyncTimerCreate" => timer_create(args, line, column)?,
        #[cfg(unix)]
        "asyncTimerCancel" => timer_cancel(args, line, column)?,
        #[cfg(unix)]
        "asyncWakeupCreate" => wakeup_create(args, line, column)?,
        #[cfg(unix)]
        "asyncWakeupSignal" => wakeup_signal(args, line, column)?,
        #[cfg(unix)]
        "asyncWakeupClose" => wakeup_close(args, line, column)?,
        _ => return Ok(None),
    };
    Ok(Some(value))
}
