use std::{
    any::Any,
    collections::VecDeque,
    panic::{self, AssertUnwindSafe},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

pub type Job<'a, S> = Box<dyn FnOnce(&mut S, &Control) + Send + 'a>;

pub type Panic = Box<dyn Any + Send + 'static>;

#[derive(Debug, Default)]
pub struct Control {
    stop: AtomicBool,
}

impl Control {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

pub fn catch<T>(body: impl FnOnce() -> T) -> Result<T, Panic> {
    panic::catch_unwind(AssertUnwindSafe(body))
}

pub fn run<S: Send>(
    jobs: Vec<Job<'_, S>>,
    workers: usize,
    new_state: impl Fn() -> S,
) -> (Vec<S>, Vec<Panic>) {
    if jobs.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let workers = workers.max(1).min(jobs.len());
    let queue = Mutex::new(VecDeque::from(jobs));
    let control = Control::default();

    thread::scope(|scope| {
        let handles: Vec<_> = (1..workers)
            .map(|_| {
                let mut state = new_state();
                let queue = &queue;
                let control = &control;
                scope.spawn(move || {
                    let panics = work(queue, control, &mut state);
                    (state, panics)
                })
            })
            .collect();

        let mut own = new_state();

        let mut panics = work(&queue, &control, &mut own);
        let mut states = vec![own];

        for handle in handles {
            match handle.join() {
                Ok((state, caught)) => {
                    states.push(state);
                    panics.extend(caught);
                }

                Err(payload) => panics.push(payload),
            }
        }
        (states, panics)
    })
}

fn work<S>(queue: &Mutex<VecDeque<Job<'_, S>>>, control: &Control, state: &mut S) -> Vec<Panic> {
    let mut panics = Vec::new();

    loop {
        if control.stopped() {
            return panics;
        }

        let job = queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front();
        let Some(job) = job else { return panics };

        if let Err(payload) = catch(|| job(state, control)) {
            panics.push(payload);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;
    use crate::Error;

    #[test]
    fn every_job_runs_exactly_once() {
        let seen = AtomicUsize::new(0);
        let jobs: Vec<Job<'_, usize>> = (0..1000)
            .map(|_| {
                let seen = &seen;
                Box::new(move |state: &mut usize, _: &Control| {
                    *state += 1;
                    seen.fetch_add(1, Ordering::Relaxed);
                }) as Job<'_, usize>
            })
            .collect();

        let (states, panics) = run(jobs, 8, || 0usize);

        assert!(panics.is_empty());
        assert_eq!(seen.load(Ordering::Relaxed), 1000);
        assert_eq!(states.iter().sum::<usize>(), 1000);
    }

    #[test]
    fn no_more_threads_are_used_than_asked_for() {
        let live = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let jobs: Vec<Job<'_, ()>> = (0..64)
            .map(|_| {
                let (live, peak) = (&live, &peak);
                Box::new(move |(): &mut (), _: &Control| {
                    let now = live.fetch_add(1, Ordering::SeqCst) + 1;

                    peak.fetch_max(now, Ordering::SeqCst);
                    std::thread::yield_now();
                    live.fetch_sub(1, Ordering::SeqCst);
                }) as Job<'_, ()>
            })
            .collect();

        run(jobs, 4, || ());

        assert!(peak.load(Ordering::SeqCst) <= 4);
    }

    #[test]
    fn stopping_leaves_running_work_alone_and_schedules_no_more() {
        let ran = AtomicUsize::new(0);
        let jobs: Vec<Job<'_, ()>> = (0..500)
            .map(|index| {
                let ran = &ran;
                Box::new(move |(): &mut (), control: &Control| {
                    ran.fetch_add(1, Ordering::SeqCst);

                    if index == 0 {
                        control.stop();
                    }
                }) as Job<'_, ()>
            })
            .collect();

        run(jobs, 4, || ());

        assert!(ran.load(Ordering::SeqCst) < 500);
    }

    #[test]
    fn an_empty_run_starts_no_threads() {
        let (states, panics) = run(Vec::<Job<'_, ()>>::new(), 8, || ());

        assert!(states.is_empty() && panics.is_empty());
    }

    const JOBS: usize = 64;
    const PANICKING: usize = 7;

    fn recorded_jobs<'a>() -> Vec<Job<'a, Vec<usize>>> {
        (0..JOBS)
            .map(|index| {
                Box::new(move |state: &mut Vec<usize>, _: &Control| {
                    state.push(index);

                    assert_ne!(index, PANICKING, "job {index} gave up");
                }) as Job<'a, Vec<usize>>
            })
            .collect()
    }

    fn assert_a_panic_is_contained(workers: usize) {
        let (states, panics) = run(recorded_jobs(), workers, Vec::new);

        let mut recorded: Vec<usize> = states.into_iter().flatten().collect();
        let messages: Vec<String> = panics
            .iter()
            .map(|payload| Error::thread_panicked(&**payload).to_string())
            .collect();

        recorded.sort_unstable();

        assert_eq!(recorded, (0..JOBS).collect::<Vec<_>>());
        assert_eq!(messages.len(), 1);
        assert!(messages[0].contains("job 7 gave up"), "{messages:?}");
    }

    #[test]
    fn a_panicking_job_on_the_calling_thread_keeps_every_result() {
        assert_a_panic_is_contained(1);
    }

    #[test]
    fn a_panicking_job_among_several_workers_keeps_every_result() {
        assert_a_panic_is_contained(4);
    }
}
