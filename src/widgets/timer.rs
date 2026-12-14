use std::time::{Duration, Instant};

use crate::event::{Event, EventCtx};
use crate::geometry::Rect;
use crate::painter::Painter;
use crate::theme::Theme;
use crate::widget::Widget;

type TickHandler = Box<dyn FnMut(&mut Timer, &mut EventCtx, Duration)>;

/// Calls a handler every `interval` while it runs: a clock, an autosave, a
/// countdown. It shows nothing and takes no input; add it to the tree anywhere,
/// like any other widget.
///
/// ```
/// # use saudade::*;
/// # use std::time::Duration;
/// let clock = Label::new(Rect::new(8, 8, 120, 16), "0 s").shared();
/// let mut seconds = 0;
/// let timer = Timer::new(Duration::from_secs(1)).on_tick(clone!(clock, move |_, _, _| {
///     seconds += 1;
///     let text = format!("{seconds} s");
///     clock.update(move |c| c.set_text(text));
/// }));
/// let root = Container::new(136, 32).add(clock).add(timer);
/// ```
///
/// The handler gets the time that really passed since the timer last fired, or
/// since it started: count that rather than the ticks, which can come late.
/// It can [`stop`](Self::stop) the timer, and anything holding the timer (a
/// [`Shared`](crate::Shared) handle) can [`start`](Self::start) it again,
/// which counts from then.
///
/// Between ticks the process sleeps, with no event to dispatch: the timer asks
/// the runtime for a tick at its next deadline
/// ([`EventCtx::request_tick_at`]).
pub struct Timer {
    interval: Duration,
    running: bool,
    /// When the handler is next due; `None` until the first tick after the
    /// timer started.
    next: Option<Instant>,
    /// When the handler last ran, or the timer started counting.
    last: Option<Instant>,
    on_tick: Option<TickHandler>,
}

impl Timer {
    /// A running timer that fires every `interval`.
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            running: true,
            next: None,
            last: None,
            on_tick: None,
        }
    }

    /// Start the timer running, or not. Builder form of
    /// [`start`](Self::start) / [`stop`](Self::stop).
    pub fn with_running(mut self, running: bool) -> Self {
        if running {
            self.start();
        } else {
            self.stop();
        }
        self
    }

    /// Call `handler` every time the timer fires, with the timer itself, the
    /// dispatch's context and the time since it last fired.
    pub fn on_tick<F>(mut self, handler: F) -> Self
    where
        F: FnMut(&mut Timer, &mut EventCtx, Duration) + 'static,
    {
        self.on_tick = Some(Box::new(handler));
        self
    }

    /// Start counting from now, if the timer isn't running already.
    pub fn start(&mut self) {
        if !self.running {
            self.running = true;
            self.next = None;
            self.last = None;
        }
    }

    /// Stop the timer: its handler won't run again until it is
    /// [started](Self::start).
    pub fn stop(&mut self) {
        self.running = false;
        self.next = None;
        self.last = None;
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    /// Fire every `interval` from now on, counting from the last time the
    /// timer fired.
    pub fn set_interval(&mut self, interval: Duration) {
        self.interval = interval;
        if let (Some(last), Some(_)) = (self.last, self.next) {
            self.next = Some(last + interval);
        }
    }

    fn tick(&mut self, now: Instant, ctx: &mut EventCtx) {
        if !self.running {
            return;
        }
        match self.next {
            // The first tick after starting: count from here.
            None => {
                self.last = Some(now);
                self.next = Some(now + self.interval);
            }
            Some(next) if now >= next => {
                let elapsed = now - self.last.unwrap_or(now);
                self.last = Some(now);
                // Keep to the beat, unless the tick came so late that the next
                // one is due already.
                let after = next + self.interval;
                self.next = Some(if after > now {
                    after
                } else {
                    now + self.interval
                });
                if let Some(mut handler) = self.on_tick.take() {
                    handler(self, ctx, elapsed);
                    ctx.note_handler_ran();
                    if self.on_tick.is_none() {
                        self.on_tick = Some(handler);
                    }
                }
            }
            // Another widget's tick.
            Some(_) => {}
        }
        if self.running
            && let Some(next) = self.next
        {
            ctx.request_tick_at(next);
        }
    }
}

impl Widget for Timer {
    fn bounds(&self) -> Rect {
        Rect::new(0, 0, 0, 0)
    }

    fn paint(&mut self, _painter: &mut Painter, _theme: &Theme) {}

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        if let Event::Tick = event {
            self.tick(Instant::now(), ctx);
        }
    }

    /// Until the first tick after starting, and whenever the deadline has
    /// passed without a tick reaching the timer — a container hands ticks only
    /// to a child holding the pointer while one does.
    fn wants_ticks(&self) -> bool {
        self.running && self.next.is_none_or(|next| Instant::now() >= next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Shared, shared};

    fn counting(interval: Duration) -> (Timer, Shared<Vec<Duration>>) {
        let fired = shared(Vec::new());
        let timer = Timer::new(interval).on_tick({
            let fired = fired.clone();
            move |_, _, elapsed| fired.update(move |f| f.push(elapsed))
        });
        (timer, fired)
    }

    #[test]
    fn fires_once_its_interval_has_passed_since_the_first_tick() {
        let (mut timer, fired) = counting(Duration::from_millis(100));
        let mut ctx = EventCtx::new();
        let t0 = Instant::now();
        assert!(timer.wants_ticks());

        timer.tick(t0, &mut ctx);
        assert!(fired.with(Vec::is_empty));
        assert!(!timer.wants_ticks());
        assert_eq!(ctx.tick_at, Some(t0 + Duration::from_millis(100)));

        timer.tick(t0 + Duration::from_millis(50), &mut ctx);
        assert!(fired.with(Vec::is_empty));

        timer.tick(t0 + Duration::from_millis(130), &mut ctx);
        assert_eq!(fired.get(), [Duration::from_millis(130)]);

        // On the beat, not 100 ms after the late tick.
        let mut ctx = EventCtx::new();
        timer.tick(t0 + Duration::from_millis(200), &mut ctx);
        assert_eq!(fired.with(|f| f[1]), Duration::from_millis(70));
        assert_eq!(ctx.tick_at, Some(t0 + Duration::from_millis(300)));
    }

    #[test]
    fn a_stopped_timer_stays_quiet_until_started_again() {
        let (mut timer, fired) = counting(Duration::from_millis(10));
        let mut ctx = EventCtx::new();
        let t0 = Instant::now();
        timer.tick(t0, &mut ctx);
        timer.stop();
        assert!(!timer.wants_ticks());
        timer.tick(t0 + Duration::from_secs(1), &mut ctx);
        assert!(fired.with(Vec::is_empty));

        timer.start();
        assert!(timer.wants_ticks());
        timer.tick(t0 + Duration::from_secs(2), &mut ctx);
        timer.tick(t0 + Duration::from_millis(2015), &mut ctx);
        assert_eq!(fired.get(), [Duration::from_millis(15)]);
    }

    #[test]
    fn the_handler_can_stop_its_timer() {
        let mut timer = Timer::new(Duration::from_millis(10)).on_tick(|t, _, _| t.stop());
        let mut ctx = EventCtx::new();
        let t0 = Instant::now();
        timer.tick(t0, &mut ctx);
        let mut ctx = EventCtx::new();
        timer.tick(t0 + Duration::from_millis(10), &mut ctx);
        assert!(!timer.is_running());
        assert_eq!(ctx.tick_at, None);
    }
}
