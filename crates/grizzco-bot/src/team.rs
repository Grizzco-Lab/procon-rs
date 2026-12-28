//! A decision's ranking shared by a team of processes: where the ranking begins the planner's
//! thread forks the others, each a copy of the whole process as it is then, copy-on-write. Only
//! the forking thread lives in a copy. The system calls are declared here, so the crate takes no
//! dependency for them.

use alloc::vec::Vec;
use core::cell::RefCell;
use core::ffi::{c_int, c_void};
use core::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

unsafe extern "C" {
    fn setpriority(which: c_int, who: u32, nice: c_int) -> c_int;
    pub(crate) fn fork() -> c_int;
    fn pipe(fds: *mut c_int) -> c_int;
    fn read(fd: c_int, buf: *mut u8, n: usize) -> isize;
    fn write(fd: c_int, buf: *const u8, n: usize) -> isize;
    fn close(fd: c_int) -> c_int;
    fn _exit(code: c_int) -> !;
    fn kill(pid: c_int, sig: c_int) -> c_int;
    pub(crate) fn wait4(
        pid: c_int,
        status: *mut c_int,
        options: c_int,
        usage: *mut RUsage,
    ) -> c_int;
    fn poll(fds: *mut PollFd, n: u64, timeout_ms: c_int) -> c_int;
    fn __errno_location() -> *mut c_int;
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        off: i64,
    ) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> c_int;
    fn prctl(option: c_int, arg: u64, ...) -> c_int;
    fn getpid() -> c_int;
    fn getppid() -> c_int;
}

/// A copy leaves with the thread that made it (`PR_SET_PDEATHSIG`), also one that waits for what
/// will never come: a lock another thread of the process held as it was copied. Such copies
/// outlived two of ten games and held their pipes
fn dies_with(parent: c_int) {
    // SAFETY: no memory passed; the parent gone before this is met by the second look
    unsafe {
        prctl(1, SIGKILL as u64);
        if getppid() != parent {
            _exit(1);
        }
    }
}

/// The calling thread, and the copies it makes, behind the others for the CPU by so much niceness (Linux: a thread's own, `PRIO_PROCESS` of none).
/// With six threads of the horizon beside a software console on 16 CPUs the game went at half its speed
pub(crate) fn give_way(by: i32) {
    // SAFETY: no memory passed
    unsafe {
        setpriority(0, 0, by);
    }
}

/// `PROT_READ | PROT_WRITE`, and `MAP_SHARED | MAP_ANONYMOUS` (Linux, x86-64 and aarch64 alike)
const PROT_RW: c_int = 3;
const MAP_SHARED_ANON: c_int = 0x01 | 0x20;

/// The size of the page a team shares ([`Team::shared`])
const PAGE: usize = 4096;

/// The counter of the page this process's team shares, where it has one ([`Team::shared`])
fn shared() -> Option<&'static AtomicU32> {
    let at = TEAM.with(|t| t.borrow().as_ref().map_or(0, |t| t.shared));
    // SAFETY: the team's page, mapped until the team ends and aligned to its size: an AtomicU32 at its start
    (at != 0).then(|| unsafe { &*(at as *const AtomicU32) })
}

/// The index of a batch's item that is the planner's process's word to every process ([`batch_taken`])
const WORD: u32 = u32::MAX;

/// `struct pollfd`
#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

/// `struct rusage` on Linux x86-64 and aarch64: two `timeval`s, then fourteen longs
#[repr(C)]
#[derive(Default)]
pub(crate) struct RUsage {
    utime: [i64; 2],
    stime: [i64; 2],
    rest: [i64; 14],
}

const POLLIN: i16 = 1;
const EINTR: c_int = 4;
const SIGKILL: c_int = 9;

/// How long the planner's process waits for a copy's part of a batch, ms: past it the copy is taken
/// as lost and the team ends, and the planner's process judges what is left itself
const ANSWER_MS: c_int = 2000;

/// The team as this process has it
struct Team {
    /// This process's place: 0 the planner's, 1.. its copies
    me: usize,
    n: usize,
    /// The planner's process: each copy's pipe up (read) and down (write), and its pid; a copy: its own up (write) and down (read)
    up: Vec<c_int>,
    down: Vec<c_int>,
    pids: Vec<c_int>,
    /// The page the team shares, made before its forks (none where it could not be): the counter of a batch taken as it goes
    /// ([`batch_taken`]), which every process of the team sees as it is
    shared: usize,
}

/// What the last team of this thread came to: its size, the batches put together, the CPU time its copies took, us (by `wait4`), the
/// copies that did not answer, the time the forks took
#[derive(Clone, Copy, Debug, Default)]
pub struct Tally {
    pub n: usize,
    pub batches: u32,
    pub copies_cpu_us: u64,
    pub lost: u32,
    pub forked_us: u64,
}

std::thread_local! {
    /// The time this process judged its own items in each batch of the decision, us, in the batches' order
    static SPENT: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    /// Each batch of the last team: its items, and each process's own time in it, us (the planner's first)
    static BATCHES: RefCell<Vec<(u32, Vec<u64>)>> = const { RefCell::new(Vec::new()) };
    static TEAM: RefCell<Option<Team>> = const { RefCell::new(None) };
    static LAST: core::cell::Cell<Tally> = const {
        core::cell::Cell::new(Tally {
            n: 1,
            batches: 0,
            copies_cpu_us: 0,
            lost: 0,
            forked_us: 0,
        })
    };
}

/// The team's size, this process with it (1 without a team)
pub fn size() -> usize {
    TEAM.with(|t| t.borrow().as_ref().map_or(1, |t| t.n))
}

/// This process's place in the team: 0 the planner's (and without a team)
pub fn me() -> usize {
    TEAM.with(|t| t.borrow().as_ref().map_or(0, |t| t.me))
}

/// What the last team came to ([`Tally`]), and nothing kept: a decision without a team has a tally of one
pub fn last() -> Tally {
    LAST.with(|l| {
        l.replace(Tally {
            n: 1,
            ..Tally::default()
        })
    })
}

impl Tally {
    /// As JSON, for a decision's line, with each batch's items and its processes' own times, ms,
    /// the last team's
    pub fn json(&self) -> serde_json::Value {
        let each = BATCHES.with(|b| core::mem::take(&mut *b.borrow_mut()));
        serde_json::json!({"n": self.n, "batches": self.batches, "copies_cpu_us": self.copies_cpu_us, "lost": self.lost,
            "forked_us": self.forked_us,
            "each": each.iter().map(|(n, us)| serde_json::json!([n, us.iter().map(|u| u / 1000).collect::<Vec<_>>()])).collect::<Vec<_>>()})
    }
}

/// Fork the team of `n` for a decision: the copies made and this process the planner's (0), or none made where `n` is under 2, a team
/// is already working, or a pipe or a fork fails (what was forked then ends)
pub fn begin(n: usize) -> bool {
    if n < 2 || TEAM.with(|t| t.borrow().is_some()) {
        return false;
    }
    let began = Instant::now();
    SPENT.with(|s| s.borrow_mut().clear());
    BATCHES.with(|b| b.borrow_mut().clear());
    // SAFETY: a new anonymous page, zeroed, shared with the copies forked after it
    let page = unsafe { mmap(core::ptr::null_mut(), PAGE, PROT_RW, MAP_SHARED_ANON, -1, 0) };
    let shared = if page as isize == -1 {
        0
    } else {
        page as usize
    };
    let mut team = Team {
        me: 0,
        n,
        up: Vec::new(),
        down: Vec::new(),
        pids: Vec::new(),
        shared,
    };
    // Both pipes of every copy made first, so that each copy can close the others'
    let mut pipes: Vec<([c_int; 2], [c_int; 2])> = Vec::new();
    for _ in 1..n {
        let (mut up, mut down) = ([0; 2], [0; 2]);
        // SAFETY: two writable ints each
        if unsafe { pipe(up.as_mut_ptr()) } != 0 || unsafe { pipe(down.as_mut_ptr()) } != 0 {
            for (u, d) in &pipes {
                for fd in u.iter().chain(d.iter()) {
                    // SAFETY: our own descriptors
                    unsafe { close(*fd) };
                }
            }
            unmap(team.shared);
            return false;
        }
        pipes.push((up, down));
    }
    // As a tree: in the rounds 1, 2, 4... every process there is forks the one so many places after
    // it, so that all are there after three rounds for a team of eight and not after seven forks
    let mut round = 1;
    while round < n {
        let to = team.me + round;
        if team.me < round && to < n {
            // SAFETY: no memory passed
            let parent = unsafe { getpid() };
            // SAFETY: the copy runs this thread alone, takes no lock and leaves by _exit ([`finish`])
            match unsafe { fork() } {
                0 => {
                    dies_with(parent);
                    team.me = to;
                    team.pids.clear();
                }
                pid if pid > 0 => team.pids.push(pid),
                _ => {}
            }
        }
        round *= 2;
    }
    if team.me > 0 {
        // A copy: its own ends kept, every other closed
        for (j, (u, d)) in pipes.iter().enumerate() {
            let its = j + 1 == team.me;
            for (fd, keep) in [(u[0], false), (u[1], its), (d[0], its), (d[1], false)] {
                if !keep {
                    // SAFETY: inherited descriptors of ours
                    unsafe { close(fd) };
                }
            }
        }
        let (u, d) = pipes[team.me - 1];
        (team.up, team.down) = (vec![u[1]], vec![d[0]]);
        TEAM.with(|t| *t.borrow_mut() = Some(team));
        return true;
    }
    // The planner's process: the copies' ends closed, its own kept
    for (u, d) in &pipes {
        // SAFETY: our own descriptors
        unsafe {
            close(u[1]);
            close(d[0]);
        }
        team.up.push(u[0]);
        team.down.push(d[1]);
    }
    if team.pids.is_empty() {
        for fd in team.up.iter().chain(&team.down) {
            // SAFETY: our own descriptors
            unsafe { close(*fd) };
        }
        unmap(team.shared);
        return false;
    }
    let forked_us = began.elapsed().as_micros() as u64;
    LAST.with(|l| {
        l.set(Tally {
            n: team.n,
            forked_us,
            ..Tally::default()
        })
    });
    TEAM.with(|t| *t.borrow_mut() = Some(team));
    true
}

std::thread_local! {
    /// The last copy [`apart`] made that has not been waited for: its pid, its pipe, and how long its fork and all of it took, us
    static APART: core::cell::Cell<Option<(c_int, c_int, [u64; 2])>> = const { core::cell::Cell::new(None) };
}

/// What `f` makes of the process as it is now, made in a copy of it that has a team of its own if
/// `f` begins one: one fork here, and this thread waits for the word
pub fn apart(f: impl FnOnce() -> Vec<u8>) -> Option<Vec<u8>> {
    let mut up = [0; 2];
    // SAFETY: two writable ints
    if size() > 1 || unsafe { pipe(up.as_mut_ptr()) } != 0 {
        return None;
    }
    let began = Instant::now();
    // SAFETY: the copy runs this thread alone, takes no lock and leaves by _exit
    let (parent, pid) = unsafe { (getpid(), fork()) };
    if pid == 0 {
        dies_with(parent);
        // SAFETY: an inherited descriptor of ours
        unsafe { close(up[0]) };
        let made = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| {
            let said = f();
            if me() > 0 {
                finish();
            }
            write_all(up[1], &(said.len() as u32).to_le_bytes());
            write_all(up[1], &said);
            finish();
            let tally = last().json().to_string();
            write_all(up[1], &(tally.len() as u32).to_le_bytes());
            write_all(up[1], tally.as_bytes());
        }));
        leave(c_int::from(made.is_err()));
    }
    let forked = began.elapsed().as_micros() as u64;
    // SAFETY: our own descriptor
    unsafe { close(up[1]) };
    let said = (pid > 0).then(|| word_of(up[0])).flatten();
    if pid < 0 || said.is_none() {
        // SAFETY: our own descriptor and our own child
        unsafe {
            close(up[0]);
            if pid > 0 {
                let (mut status, mut usage) = (0, RUsage::default());
                kill(pid, SIGKILL);
                wait4(pid, &mut status, 0, &mut usage);
            }
        }
        return None;
    }
    APART.with(|a| {
        a.set(Some((
            pid,
            up[0],
            [forked, began.elapsed().as_micros() as u64],
        )))
    });
    said
}

/// What the copy before came to: its team's tally as it told it, and how long its look took from the fork to the word. Nothing without one
pub fn before() -> serde_json::Value {
    let Some((pid, fd, us)) = APART.with(|a| a.take()) else {
        return serde_json::Value::Null;
    };
    let said = word_of(fd).and_then(|b| serde_json::from_slice(&b).ok());
    let (mut status, mut usage) = (0, RUsage::default());
    // SAFETY: our own descriptor and our own child, which has told its last
    unsafe {
        close(fd);
        wait4(pid, &mut status, 0, &mut usage);
    }
    let mut said: serde_json::Value = said.unwrap_or_default();
    (said["fork_us"], said["took_us"]) = (us[0].into(), us[1].into());
    said
}

/// A word from a pipe: its length, then as many bytes
fn word_of(fd: c_int) -> Option<Vec<u8>> {
    let mut long = [0u8; 4];
    if !ready(fd, ANSWER_MS) || !read_all(fd, &mut long) {
        return None;
    }
    let mut said = vec![0u8; u32::from_le_bytes(long) as usize];
    read_all(fd, &mut said).then_some(said)
}

/// All of `buf` written, through interruptions; false where the pipe broke
fn write_all(fd: c_int, mut buf: &[u8]) -> bool {
    while !buf.is_empty() {
        // SAFETY: a readable slice
        let r = unsafe { write(fd, buf.as_ptr(), buf.len()) };
        if r < 0 {
            // SAFETY: this thread's errno
            if unsafe { *__errno_location() } == EINTR {
                continue;
            }
            return false;
        }
        buf = &buf[r as usize..];
    }
    true
}

/// `buf` filled, through interruptions; false at the pipe's end or where it broke
fn read_all(fd: c_int, mut buf: &mut [u8]) -> bool {
    while !buf.is_empty() {
        // SAFETY: a writable slice
        let r = unsafe { read(fd, buf.as_mut_ptr(), buf.len()) };
        if r < 0 {
            // SAFETY: this thread's errno
            if unsafe { *__errno_location() } == EINTR {
                continue;
            }
            return false;
        }
        if r == 0 {
            return false;
        }
        buf = &mut core::mem::take(&mut buf)[r as usize..];
    }
    true
}

/// Whether `fd` has something to read within `ms`
fn ready(fd: c_int, ms: c_int) -> bool {
    let mut p = PollFd {
        fd,
        events: POLLIN,
        revents: 0,
    };
    loop {
        // SAFETY: one pollfd
        let r = unsafe { poll(&mut p, 1, ms) };
        if r < 0 {
            // SAFETY: this thread's errno
            if unsafe { *__errno_location() } == EINTR {
                continue;
            }
            return false;
        }
        return r > 0;
    }
}

/// A batch's items as one message: their count, then each one's index, length and bytes
fn message(items: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + items.iter().map(|i| 8 + i.1.len()).sum::<usize>());
    out.extend_from_slice(&(items.len() as u32).to_le_bytes());
    for (index, bytes) in items {
        out.extend_from_slice(&index.to_le_bytes());
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(bytes);
    }
    out
}

/// A message read, its items appended to `items`; false where the pipe ended or broke (`wait` ms for its first bytes, none: no limit)
fn take_message(fd: c_int, wait: Option<c_int>, items: &mut Vec<(u32, Vec<u8>)>) -> bool {
    if let Some(ms) = wait
        && !ready(fd, ms)
    {
        return false;
    }
    let mut word = [0u8; 4];
    if !read_all(fd, &mut word) {
        return false;
    }
    let count = u32::from_le_bytes(word);
    for _ in 0..count {
        let mut head = [0u8; 8];
        if !read_all(fd, &mut head) {
            return false;
        }
        let index = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let mut bytes = vec![0u8; len];
        if !read_all(fd, &mut bytes) {
            return false;
        }
        items.push((index, bytes));
    }
    true
}

/// Each copy's part given to all, with the items the planner adds once every copy's part is in and before the whole goes back
pub fn exchange_said(
    mine: Vec<(u32, Vec<u8>)>,
    stop: bool,
    said: impl FnOnce() -> Vec<(u32, Vec<u8>)>,
) -> Option<Vec<(u32, Vec<u8>)>> {
    let me = me();
    if size() < 2 {
        return Some(mine);
    }
    if me > 0 {
        let (up, down) = TEAM.with(|t| {
            let t = t.borrow();
            let t = t.as_ref().expect("a team");
            (t.up[0], t.down[0])
        });
        let mut all = Vec::new();
        if !write_all(up, &message(&mine)) || !take_message(down, None, &mut all) {
            leave(1);
        }
        return Some(all);
    }
    if stop {
        end(true);
        return None;
    }
    let (ups, downs) = TEAM.with(|t| {
        let t = t.borrow();
        let t = t.as_ref().expect("a team");
        (t.up.clone(), t.down.clone())
    });
    let mut all = mine;
    for fd in &ups {
        if !take_message(*fd, Some(ANSWER_MS), &mut all) {
            LAST.with(|l| {
                let mut v = l.get();
                v.lost += 1;
                l.set(v);
            });
            end(true);
            return None;
        }
    }
    all.extend(said());
    all.sort_by_key(|i| i.0);
    let whole = message(&all);
    for fd in &downs {
        if !write_all(*fd, &whole) {
            end(true);
            return None;
        }
    }
    LAST.with(|l| {
        let mut v = l.get();
        v.batches += 1;
        l.set(v);
    });
    Some(all)
}

/// A copy leaves, nothing of the process's undone or flushed
pub(crate) fn leave(code: c_int) -> ! {
    // SAFETY: the copy's own end, as `begin` made it
    unsafe { _exit(code) }
}

/// The team ends for the decision: a copy leaves; the planner's process closes its pipes, which a copy meets at its next batch and
/// leaves by, stops them at once with `kill_now` (the decision given up, or a copy lost), and waits for them, their CPU time noted
pub fn end(kill_now: bool) {
    let Some(team) = TEAM.with(|t| t.borrow_mut().take()) else {
        return;
    };
    if team.me > 0 {
        // A copy's word as it leaves: the time it spent on each batch
        let spent = SPENT.with(|s| core::mem::take(&mut *s.borrow_mut()));
        let mut word = Vec::with_capacity(8 + 8 * spent.len());
        word.extend_from_slice(&(spent.len() as u64).to_le_bytes());
        for s in &spent {
            word.extend_from_slice(&s.to_le_bytes());
        }
        write_all(team.up[0], &word);
        for pid in &team.pids {
            let (mut status, mut usage) = (0, RUsage::default());
            // SAFETY: a copy this one made, which leaves at the same word
            unsafe { wait4(*pid, &mut status, 0, &mut usage) };
        }
        leave(0);
    }
    let mine = SPENT.with(|s| core::mem::take(&mut *s.borrow_mut()));
    let mut each: Vec<Vec<u64>> = mine.iter().map(|&u| vec![u]).collect();
    if !kill_now {
        for fd in &team.up {
            let mut word = [0u8; 8];
            if ready(*fd, ANSWER_MS) && read_all(*fd, &mut word) {
                let count = u64::from_le_bytes(word) as usize;
                let mut spent = vec![0u8; 8 * count.min(1024)];
                if read_all(*fd, &mut spent) {
                    for (k, s) in spent.as_chunks().0.iter().enumerate() {
                        if let Some(e) = each.get_mut(k) {
                            e.push(u64::from_le_bytes(*s));
                        }
                    }
                }
            }
        }
    }
    BATCHES.with(|b| {
        *b.borrow_mut() = each.into_iter().map(|us| (0, us)).collect();
    });
    for fd in team.up.iter().chain(team.down.iter()) {
        // SAFETY: our own descriptors
        unsafe { close(*fd) };
    }
    if kill_now {
        for pid in &team.pids {
            // SAFETY: our own child
            unsafe { kill(*pid, SIGKILL) };
        }
    }
    let mut cpu = 0u64;
    for pid in &team.pids {
        let mut status = 0;
        let mut usage = RUsage::default();
        // SAFETY: our own child; it leaves at its pipe's end, and SIGKILL where it does not within the wait
        let mut done = unsafe { wait4(*pid, &mut status, 1, &mut usage) };
        if done == 0 {
            let began = Instant::now();
            while done == 0 && began.elapsed().as_millis() < 200 {
                std::thread::sleep(core::time::Duration::from_millis(1));
                done = unsafe { wait4(*pid, &mut status, 1, &mut usage) };
            }
            if done == 0 {
                unsafe {
                    kill(*pid, SIGKILL);
                    wait4(*pid, &mut status, 0, &mut usage);
                }
            }
        }
        cpu += (usage.utime[0] as u64 + usage.stime[0] as u64) * 1_000_000
            + usage.utime[1] as u64
            + usage.stime[1] as u64;
    }
    LAST.with(|l| {
        let mut v = l.get();
        v.copies_cpu_us = cpu;
        l.set(v);
    });
    unmap(team.shared);
}

/// A team's shared page given back, where it had one
fn unmap(at: usize) {
    if at != 0 {
        // SAFETY: the page `begin` mapped, which no process of the team reads any more
        unsafe { munmap(at as *mut c_void, PAGE) };
    }
}

/// The decision's end for the team: the copies leave, the planner's process goes on alone
pub fn finish() {
    end(false);
}

std::thread_local! {
    /// A newer decision was asked for the one being judged: the team ends at its next batch
    static STOP: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

/// Whether a newer decision was asked for the one being judged
fn stop_asked() -> bool {
    STOP.with(|s| s.get())
}

/// A batch of `n` items the team takes as it goes (a look's
/// tries): each process takes the next item no one has taken (the counter the team
/// shares, [`Team::shared`]) and does it, while `over` says the time is not over; so the items done
/// are the first ones, whoever did them, each done whole
pub fn batch_taken<T>(
    n: usize,
    mut over: impl FnMut() -> bool,
    mut one: impl FnMut(usize) -> T,
    put: impl Fn(&mut Enc, &T),
    get: impl Fn(&mut Dec) -> T,
    say: impl FnOnce() -> bool,
) -> (Vec<Option<T>>, bool) {
    let mut out: Vec<Option<T>> = (0..n).map(|_| None).collect();
    let counter = shared().filter(|_| size() > 1);
    let Some(counter) = counter else {
        for (i, slot) in out.iter_mut().enumerate() {
            if i % 16 == 0 && over() {
                break;
            }
            *slot = Some(one(i));
        }
        return (out, say());
    };
    let copy = me() > 0;
    let began = Instant::now();
    let mut mine = Vec::new();
    let mut taken = 0usize;
    while !over() {
        let i = counter.fetch_add(1, Ordering::SeqCst) as usize;
        if i >= n {
            break;
        }
        taken = taken.max(i + 1);
        // A copy that fails leaves, and the planner's process does its items
        let v = if copy {
            match std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| one(i))) {
                Ok(v) => v,
                Err(_) => leave(1),
            }
        } else {
            one(i)
        };
        let mut e = Enc::default();
        put(&mut e, &v);
        mine.push((i as u32, e.0));
        out[i] = Some(v);
    }
    SPENT.with(|s| s.borrow_mut().push(began.elapsed().as_micros() as u64));
    let mut word = None;
    let mut say = Some(say);
    let all = exchange_said(mine, stop_asked(), || {
        // Every copy's part is in, and none takes another before the whole is back: the counter ready for the next batch
        let taken_all = counter.swap(0, Ordering::SeqCst) as usize;
        taken = taken.max(taken_all.min(n));
        let w = say.take().is_some_and(|f| f());
        word = Some(w);
        vec![(WORD, vec![u8::from(w)])]
    });
    match all {
        Some(all) => {
            for (i, bytes) in all {
                if i == WORD {
                    word = bytes.first().map(|b| *b != 0);
                } else if let Some(slot) = out.get_mut(i as usize)
                    && slot.is_none()
                {
                    *slot = Some(get(&mut Dec::new(&bytes)));
                }
            }
        }
        None => {
            // The team ended (its page with it): what a lost copy had taken done here, then on alone, as the time allows
            for (i, slot) in out.iter_mut().enumerate() {
                if slot.is_none() && (i < taken || !over()) {
                    *slot = Some(one(i));
                }
            }
        }
    }
    let word = word.unwrap_or_else(|| say.take().is_some_and(|f| f()));
    (out, word)
}

/// Bytes put together for a pipe: little-endian numbers, lengths before their items
#[derive(Default)]
pub struct Enc(pub Vec<u8>);

impl Enc {
    pub fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_bits().to_le_bytes());
    }
}

std::thread_local! {
    /// The names a verdict's hits are by, each made once in this process (they are the code's own words, few)
    static NAMES: RefCell<alloc::collections::BTreeMap<alloc::string::String, &'static str>> =
        const { RefCell::new(alloc::collections::BTreeMap::new()) };
}

/// Bytes from a pipe read back as [`Enc`] put them; a short message reads as zeros, which the exchange's framing does not let come
pub struct Dec<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Dec<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let mut out = [0u8; N];
        if let Some(s) = self.bytes.get(self.at..self.at + N) {
            out.copy_from_slice(s);
        }
        self.at += N;
        out
    }
    pub fn f32(&mut self) -> f32 {
        f32::from_bits(u32::from_le_bytes(self.take()))
    }
}
