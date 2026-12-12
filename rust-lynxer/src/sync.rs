use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::ThreadId;

use crate::error::Diagnostic;
use crate::value::Value;

struct MutexStatus {
    locked: bool,
    owner: Option<ThreadId>,
}

struct NativeMutex {
    status: Mutex<MutexStatus>,
    available: Condvar,
    waiters: AtomicUsize,
}

struct NativeCondition {
    condition: Condvar,
    waiters: AtomicUsize,
}

struct NativeSemaphore {
    count: Mutex<i64>,
    available: Condvar,
    waiters: AtomicUsize,
}

#[derive(Default)]
struct Registry {
    next_handle: i64,
    mutexes: HashMap<i64, Arc<NativeMutex>>,
    conditions: HashMap<i64, Arc<NativeCondition>>,
    semaphores: HashMap<i64, Arc<NativeSemaphore>>,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        Mutex::new(Registry {
            next_handle: 1,
            ..Registry::default()
        })
    })
}

fn fail(message: impl Into<String>, line: i32, column: i32) -> Diagnostic {
    Diagnostic::new(message, line, column)
}

fn int(value: &Value) -> Option<i64> {
    match value {
        Value::Int(value) => Some(*value),
        _ => None,
    }
}

fn handle_arg(
    args: &[Value],
    index: usize,
    function: &str,
    kind: &str,
    line: i32,
    column: i32,
) -> Result<i64, Diagnostic> {
    let handle = args.get(index).and_then(int).filter(|handle| *handle > 0);
    handle.ok_or_else(|| {
        fail(
            format!("{function}() expects a {kind} handle"),
            line,
            column,
        )
    })
}

fn next_handle(registry: &mut Registry, line: i32, column: i32) -> Result<i64, Diagnostic> {
    let handle = registry.next_handle;
    registry.next_handle = registry.next_handle.checked_add(1).ok_or_else(|| {
        fail(
            "native synchronization handle space exhausted",
            line,
            column,
        )
    })?;
    Ok(handle)
}

fn mutex(handle: i64, line: i32, column: i32) -> Result<Arc<NativeMutex>, Diagnostic> {
    registry()
        .lock()
        .expect("synchronization registry mutex poisoned")
        .mutexes
        .get(&handle)
        .cloned()
        .ok_or_else(|| fail("unknown native mutex handle", line, column))
}

fn condition(handle: i64, line: i32, column: i32) -> Result<Arc<NativeCondition>, Diagnostic> {
    registry()
        .lock()
        .expect("synchronization registry mutex poisoned")
        .conditions
        .get(&handle)
        .cloned()
        .ok_or_else(|| fail("unknown native condition handle", line, column))
}

fn semaphore(handle: i64, line: i32, column: i32) -> Result<Arc<NativeSemaphore>, Diagnostic> {
    registry()
        .lock()
        .expect("synchronization registry mutex poisoned")
        .semaphores
        .get(&handle)
        .cloned()
        .ok_or_else(|| fail("unknown native semaphore handle", line, column))
}

fn mutex_create(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if !args.is_empty() {
        return Err(fail(
            "nativeMutexCreate() expects no arguments",
            line,
            column,
        ));
    }
    let mut registry = registry()
        .lock()
        .expect("synchronization registry mutex poisoned");
    let handle = next_handle(&mut registry, line, column)?;
    registry.mutexes.insert(
        handle,
        Arc::new(NativeMutex {
            status: Mutex::new(MutexStatus {
                locked: false,
                owner: None,
            }),
            available: Condvar::new(),
            waiters: AtomicUsize::new(0),
        }),
    );
    Ok(Value::Int(handle))
}

fn mutex_lock(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "nativeMutexLock(mutex) expects a mutex handle",
            line,
            column,
        ));
    }
    let handle = handle_arg(args, 0, "nativeMutexLock", "mutex", line, column)?;
    let mutex = mutex(handle, line, column)?;
    let mut status = mutex.status.lock().expect("native mutex state poisoned");
    if status.locked {
        mutex.waiters.fetch_add(1, Ordering::Relaxed);
        while status.locked {
            status = mutex
                .available
                .wait(status)
                .expect("native mutex state poisoned while waiting");
        }
        mutex.waiters.fetch_sub(1, Ordering::Relaxed);
    }
    status.locked = true;
    status.owner = Some(std::thread::current().id());
    Ok(Value::Int(0))
}

fn mutex_try_lock(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "nativeMutexTryLock(mutex) expects a mutex handle",
            line,
            column,
        ));
    }
    let handle = handle_arg(args, 0, "nativeMutexTryLock", "mutex", line, column)?;
    let mutex = mutex(handle, line, column)?;
    let mut status = mutex.status.lock().expect("native mutex state poisoned");
    if status.locked {
        return Ok(Value::Bool(false));
    }
    status.locked = true;
    status.owner = Some(std::thread::current().id());
    Ok(Value::Bool(true))
}

fn mutex_unlock(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "nativeMutexUnlock(mutex) expects a mutex handle",
            line,
            column,
        ));
    }
    let handle = handle_arg(args, 0, "nativeMutexUnlock", "mutex", line, column)?;
    let mutex = mutex(handle, line, column)?;
    let mut status = mutex.status.lock().expect("native mutex state poisoned");
    if !status.locked {
        return Err(fail(
            "nativeMutexUnlock() called on an unlocked mutex",
            line,
            column,
        ));
    }
    if status.owner != Some(std::thread::current().id()) {
        return Err(fail(
            "nativeMutexUnlock() must be called by the thread that locked it",
            line,
            column,
        ));
    }
    status.locked = false;
    status.owner = None;
    mutex.available.notify_one();
    Ok(Value::Int(0))
}

fn mutex_close(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "nativeMutexClose(mutex) expects a mutex handle",
            line,
            column,
        ));
    }
    let handle = handle_arg(args, 0, "nativeMutexClose", "mutex", line, column)?;
    let mutex = mutex(handle, line, column)?;
    let status = mutex.status.lock().expect("native mutex state poisoned");
    if status.locked {
        return Err(fail("cannot close a locked native mutex", line, column));
    }
    if mutex.waiters.load(Ordering::Relaxed) > 0 {
        return Err(fail(
            "cannot close a native mutex while a thread is waiting on it",
            line,
            column,
        ));
    }
    drop(status);
    registry()
        .lock()
        .expect("synchronization registry mutex poisoned")
        .mutexes
        .remove(&handle);
    Ok(Value::Int(0))
}

/// Release a managed mutex while the interpreter runs a deferred task that
/// needs it (the C++ interpreter releases its lock during a blocking wait).
pub fn release_mutex_for_task(handle: &Value, line: i32, column: i32) -> Result<(), Diagnostic> {
    let handle = handle_arg(
        std::slice::from_ref(handle),
        0,
        "nativeConditionWait",
        "mutex",
        line,
        column,
    )?;
    let mutex = mutex(handle, line, column)?;
    let mut status = mutex.status.lock().expect("native mutex state poisoned");
    status.locked = false;
    status.owner = None;
    mutex.available.notify_one();
    Ok(())
}

/// Reacquire a mutex after a deferred task has run.
pub fn acquire_mutex_for_task(handle: &Value, line: i32, column: i32) -> Result<(), Diagnostic> {
    let handle = handle_arg(
        std::slice::from_ref(handle),
        0,
        "nativeConditionWait",
        "mutex",
        line,
        column,
    )?;
    let mutex = mutex(handle, line, column)?;
    let mut status = mutex.status.lock().expect("native mutex state poisoned");
    while status.locked {
        status = mutex
            .available
            .wait(status)
            .expect("native mutex state poisoned while waiting");
    }
    status.locked = true;
    status.owner = Some(std::thread::current().id());
    Ok(())
}

fn condition_create(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if !args.is_empty() {
        return Err(fail(
            "nativeConditionCreate() expects no arguments",
            line,
            column,
        ));
    }
    let mut registry = registry()
        .lock()
        .expect("synchronization registry mutex poisoned");
    let handle = next_handle(&mut registry, line, column)?;
    registry.conditions.insert(
        handle,
        Arc::new(NativeCondition {
            condition: Condvar::new(),
            waiters: AtomicUsize::new(0),
        }),
    );
    Ok(Value::Int(handle))
}

fn condition_operation(
    args: &[Value],
    name: &str,
    all: bool,
    wait: bool,
    line: i32,
    column: i32,
) -> Result<Value, Diagnostic> {
    if args.len() != 2 {
        return Err(fail(
            format!("{name}(condition, mutex) expects a condition and a mutex"),
            line,
            column,
        ));
    }
    let condition_handle = handle_arg(args, 0, name, "condition", line, column)?;
    let mutex_handle = handle_arg(args, 1, name, "mutex", line, column)?;
    let condition = condition(condition_handle, line, column)?;
    let mutex = mutex(mutex_handle, line, column)?;
    let mut status = mutex.status.lock().expect("native mutex state poisoned");
    if !status.locked || status.owner != Some(std::thread::current().id()) {
        return Err(fail(
            format!("{name}() requires the calling thread to hold the mutex"),
            line,
            column,
        ));
    }
    if wait {
        status.locked = false;
        status.owner = None;
        mutex.available.notify_one();
        condition.waiters.fetch_add(1, Ordering::Relaxed);
        status = condition
            .condition
            .wait(status)
            .expect("native mutex state poisoned while waiting");
        condition.waiters.fetch_sub(1, Ordering::Relaxed);
        while status.locked {
            status = mutex
                .available
                .wait(status)
                .expect("native mutex state poisoned while waiting");
        }
        status.locked = true;
        status.owner = Some(std::thread::current().id());
    } else {
        drop(status);
        if all {
            condition.condition.notify_all();
        } else {
            condition.condition.notify_one();
        }
    }
    Ok(Value::Int(0))
}

fn condition_close(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "nativeConditionClose(condition) expects a condition handle",
            line,
            column,
        ));
    }
    let handle = handle_arg(args, 0, "nativeConditionClose", "condition", line, column)?;
    let condition = condition(handle, line, column)?;
    if condition.waiters.load(Ordering::Relaxed) > 0 {
        return Err(fail(
            "cannot close a native condition while a thread is waiting on it",
            line,
            column,
        ));
    }
    registry()
        .lock()
        .expect("synchronization registry mutex poisoned")
        .conditions
        .remove(&handle);
    Ok(Value::Int(0))
}

fn semaphore_create(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 || int(&args[0]).is_none_or(|value| value < 0) {
        return Err(fail(
            "nativeSemaphoreCreate(initial) expects a non-negative integer",
            line,
            column,
        ));
    }
    let mut registry = registry()
        .lock()
        .expect("synchronization registry mutex poisoned");
    let handle = next_handle(&mut registry, line, column)?;
    registry.semaphores.insert(
        handle,
        Arc::new(NativeSemaphore {
            count: Mutex::new(int(&args[0]).expect("initial count validated")),
            available: Condvar::new(),
            waiters: AtomicUsize::new(0),
        }),
    );
    Ok(Value::Int(handle))
}

fn semaphore_wait(
    args: &[Value],
    try_wait: bool,
    line: i32,
    column: i32,
) -> Result<Value, Diagnostic> {
    let name = if try_wait {
        "nativeSemaphoreTryWait"
    } else {
        "nativeSemaphoreWait"
    };
    if args.len() != 1 {
        return Err(fail(
            format!("{name}(semaphore) expects a semaphore handle"),
            line,
            column,
        ));
    }
    let handle = handle_arg(args, 0, name, "semaphore", line, column)?;
    let semaphore = semaphore(handle, line, column)?;
    let mut count = semaphore
        .count
        .lock()
        .expect("native semaphore state poisoned");
    if try_wait && *count == 0 {
        return Ok(Value::Bool(false));
    }
    if !try_wait && *count == 0 {
        semaphore.waiters.fetch_add(1, Ordering::Relaxed);
        while *count == 0 {
            count = semaphore
                .available
                .wait(count)
                .expect("native semaphore state poisoned while waiting");
        }
        semaphore.waiters.fetch_sub(1, Ordering::Relaxed);
    }
    *count -= 1;
    Ok(if try_wait {
        Value::Bool(true)
    } else {
        Value::Int(0)
    })
}

fn semaphore_post(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "nativeSemaphorePost(semaphore) expects a semaphore handle",
            line,
            column,
        ));
    }
    let handle = handle_arg(args, 0, "nativeSemaphorePost", "semaphore", line, column)?;
    let semaphore = semaphore(handle, line, column)?;
    let mut count = semaphore
        .count
        .lock()
        .expect("native semaphore state poisoned");
    *count = count.saturating_add(1);
    semaphore.available.notify_one();
    Ok(Value::Int(0))
}

fn semaphore_close(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "nativeSemaphoreClose(semaphore) expects a semaphore handle",
            line,
            column,
        ));
    }
    let handle = handle_arg(args, 0, "nativeSemaphoreClose", "semaphore", line, column)?;
    let semaphore = semaphore(handle, line, column)?;
    if semaphore.waiters.load(Ordering::Relaxed) > 0 {
        return Err(fail(
            "cannot close a native semaphore while a thread is waiting on it",
            line,
            column,
        ));
    }
    registry()
        .lock()
        .expect("synchronization registry mutex poisoned")
        .semaphores
        .remove(&handle);
    Ok(Value::Int(0))
}

pub fn call(
    name: &str,
    args: &[Value],
    line: i32,
    column: i32,
) -> Result<Option<Value>, Diagnostic> {
    let value = match name {
        "nativeMutexCreate" => mutex_create(args, line, column)?,
        "nativeMutexLock" => mutex_lock(args, line, column)?,
        "nativeMutexTryLock" => mutex_try_lock(args, line, column)?,
        "nativeMutexUnlock" => mutex_unlock(args, line, column)?,
        "nativeMutexClose" => mutex_close(args, line, column)?,
        "nativeConditionCreate" => condition_create(args, line, column)?,
        "nativeConditionWait" => condition_operation(args, name, false, true, line, column)?,
        "nativeConditionNotify" => condition_operation(args, name, false, false, line, column)?,
        "nativeConditionNotifyAll" => condition_operation(args, name, true, false, line, column)?,
        "nativeConditionClose" => condition_close(args, line, column)?,
        "nativeSemaphoreCreate" => semaphore_create(args, line, column)?,
        "nativeSemaphoreWait" => semaphore_wait(args, false, line, column)?,
        "nativeSemaphoreTryWait" => semaphore_wait(args, true, line, column)?,
        "nativeSemaphorePost" => semaphore_post(args, line, column)?,
        "nativeSemaphoreClose" => semaphore_close(args, line, column)?,
        _ => return Ok(None),
    };
    Ok(Some(value))
}
