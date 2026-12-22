//! Touchscreen input.
//!
//! GPUI turns raw touches into taps, kinetic scrolling and long presses, but its Linux backend
//! never binds `wl_touch`, so on Wayland no touches reach it ([`wayland`] supplies them). It also
//! has no two-finger recogniser: [`Contacts`] turns a second finger into [`PinchEvent`]s, the
//! same event a touchpad pinch gives.
//!
//! Under X11 and on Windows GPUI gets touches as the mouse events the system emulates.

use std::time::{Duration, Instant};

use gpui_kit::component::tooltip::TooltipDefaults;
use gpui_kit::*;

/// One change to the fingers on a window, in window coordinates. `finger` may be reused after
/// it lifts.
#[derive(Clone, Copy, Debug)]
pub enum Contact {
    Down { finger: i32, at: Point<Pixels> },
    Move { finger: i32, at: Point<Pixels> },
    Up { finger: i32 },
    /// End of a group of changes that happened at the same time.
    Frame,
    /// The system took the touches over (a compositor gesture, a closed window).
    /// Only Wayland reports it.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Cancel,
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    finger: i32,
    at: Point<Pixels>,
}

#[derive(Debug, Default)]
enum Gesture {
    #[default]
    None,
    /// One finger, handed to GPUI's recogniser.
    Single(TouchId, Finger),
    Pinch { fingers: [Finger; 2], distance: f32, moved: bool },
    /// A pinch ended with fingers still down; they do nothing until all have lifted.
    Spent,
}

/// Turns the fingers on one window into GPUI input.
#[derive(Debug, Default)]
pub struct Contacts {
    down: Vec<i32>,
    gesture: Gesture,
    /// GPUI must never see a touch id twice.
    next_id: u64,
}

/// Fingers closer than this count as this far apart, so a pinch cannot blow up near zero.
const MIN_DISTANCE: f32 = 20.0;

fn distance(f: &[Finger; 2]) -> f32 {
    let d = f[0].at - f[1].at;
    f32::from(d.x).hypot(f32::from(d.y)).max(MIN_DISTANCE)
}

fn pinch(f: &[Finger; 2], delta: f32, phase: TouchPhase) -> PlatformInput {
    let position = point((f[0].at.x + f[1].at.x) / 2., (f[0].at.y + f[1].at.y) / 2.);
    PlatformInput::Pinch(PinchEvent { position, delta, phase, modifiers: Modifiers::default() })
}

fn touch(id: TouchId, position: Point<Pixels>, phase: TouchPhase) -> PlatformInput {
    PlatformInput::Touch(TouchEvent { id, phase, position, ..Default::default() })
}

impl Contacts {
    pub fn feed(&mut self, contact: Contact) -> Vec<PlatformInput> {
        let mut out = Vec::new();
        match contact {
            Contact::Down { finger, at } => {
                self.down.push(finger);
                let new = Finger { finger, at };
                match &self.gesture {
                    Gesture::None => {
                        let id = TouchId(self.next_id);
                        self.next_id += 1;
                        self.gesture = Gesture::Single(id, new);
                        out.push(touch(id, at, TouchPhase::Started));
                    }
                    Gesture::Single(id, first) => {
                        out.push(touch(*id, first.at, TouchPhase::Cancelled));
                        let fingers = [*first, new];
                        out.push(pinch(&fingers, 0.0, TouchPhase::Started));
                        self.gesture = Gesture::Pinch { distance: distance(&fingers), fingers, moved: false };
                    }
                    Gesture::Pinch { .. } | Gesture::Spent => {}
                }
            }
            Contact::Move { finger, at } => match &mut self.gesture {
                Gesture::Single(id, f) if f.finger == finger => {
                    f.at = at;
                    out.push(touch(*id, at, TouchPhase::Moved));
                }
                Gesture::Pinch { fingers, moved, .. } => {
                    if let Some(f) = fingers.iter_mut().find(|f| f.finger == finger) {
                        f.at = at;
                        *moved = true;
                    }
                }
                _ => {}
            },
            Contact::Up { finger } => {
                self.down.retain(|f| *f != finger);
                match &self.gesture {
                    Gesture::Single(id, f) if f.finger == finger => {
                        out.push(touch(*id, f.at, TouchPhase::Ended));
                        self.gesture = Gesture::None;
                    }
                    Gesture::Pinch { fingers, .. } if fingers.iter().any(|f| f.finger == finger) => {
                        out.push(pinch(fingers, 0.0, TouchPhase::Ended));
                        self.gesture = Gesture::Spent;
                    }
                    _ => {}
                }
                if self.down.is_empty() {
                    self.gesture = Gesture::None;
                }
            }
            // both fingers of a pinch move in one frame: one zoom step for the pair
            Contact::Frame => {
                if let Gesture::Pinch { fingers, distance: last, moved } = &mut self.gesture {
                    if std::mem::take(moved) {
                        let now = distance(fingers);
                        out.push(pinch(fingers, now / *last - 1.0, TouchPhase::Moved));
                        *last = now;
                    }
                }
            }
            Contact::Cancel => {
                match &self.gesture {
                    Gesture::Single(id, f) => out.push(touch(*id, f.at, TouchPhase::Cancelled)),
                    Gesture::Pinch { fingers, .. } => out.push(pinch(fingers, 0.0, TouchPhase::Cancelled)),
                    Gesture::None | Gesture::Spent => {}
                }
                self.down.clear();
                self.gesture = Gesture::None;
            }
        }
        out
    }
}

/// How long a finger rests before what is under it is highlighted: long enough that starting
/// to scroll does not flash the rows passed over.
const HOVER_DELAY: Duration = Duration::from_millis(100);
/// How far a resting finger may wander; the distance at which GPUI starts scrolling.
const HOVER_SLOP: f64 = 8.0;

/// The finger on the screen while it could still become a tap or long press.
struct Resting {
    start: Point<Pixels>,
    at: Point<Pixels>,
    /// It counts as hovering.
    hovering: bool,
    _delay: Task<()>,
}
impl Global for Resting {}

/// When a finger, or the momentum it left, last scrolled something.
struct LastScroll(Instant);
impl Global for LastScroll {}

/// Waits for scrolling to end after a finger lifts.
struct Settling {
    _wait: Task<()>,
}
impl Global for Settling {}

/// Momentum scrolls every frame; this long without any means it is over.
const SCROLL_QUIET: Duration = Duration::from_millis(150);

/// Whether hovering a control brings up its tooltip. GPUI keeps the pointer where a finger was,
/// so without this a tap or swipe counts as resting the mouse there.
fn allow_tooltips(allow: bool, cx: &mut App) {
    let delay = if allow { TooltipDefaults::new().show_delay() } else { Duration::from_secs(3600) };
    let defaults = TooltipDefaults::global(cx);
    if defaults.show_delay() != delay {
        defaults.with_show_delay(delay).install(cx);
    }
}

/// Sends input from [`Contacts`] to `window`. A finger held still also hovers, like a mouse at
/// that spot, until it lifts or starts to scroll.
pub fn deliver(events: Vec<PlatformInput>, window: &mut Window, cx: &mut App) {
    for ev in events {
        let touch = match &ev {
            PlatformInput::Touch(t) => Some(t.clone()),
            _ => None,
        };
        let pinch = match &ev {
            PlatformInput::Pinch(p) => Some(p.phase),
            _ => None,
        };
        if touch.as_ref().is_some_and(|t| t.phase == TouchPhase::Started) || pinch == Some(TouchPhase::Started) {
            if cx.has_global::<Settling>() {
                cx.remove_global::<Settling>();
            }
            allow_tooltips(false, cx);
        }
        window.dispatch_event(ev, cx);
        if matches!(pinch, Some(TouchPhase::Ended | TouchPhase::Cancelled)) {
            leave_window(window, cx);
        }
        let Some(t) = touch else { continue };
        match t.phase {
            TouchPhase::Started => {
                let delay = window.spawn(cx, async move |cx| {
                    cx.background_executor().timer(HOVER_DELAY).await;
                    let _ = cx.update(|window, cx| {
                        // a replayed mouse drag has its button down; a plain move would end it
                        if cx.has_global::<Resting>() && !cx.has_global::<MouseDrag>() {
                            cx.global_mut::<Resting>().hovering = true;
                            allow_tooltips(true, cx);
                            // a redraw may have begun the hover already, without its tooltip
                            exit(window, cx);
                            hover(window, cx);
                        }
                    });
                });
                cx.set_global(Resting { start: t.position, at: t.position, hovering: false, _delay: delay });
            }
            TouchPhase::Moved => {
                if let Some(r) = cx.try_global::<Resting>() {
                    if (t.position - r.start).magnitude() > HOVER_SLOP {
                        let hovering = cx.remove_global::<Resting>().hovering;
                        allow_tooltips(false, cx);
                        if hovering {
                            exit(window, cx);
                        }
                    } else {
                        cx.global_mut::<Resting>().at = t.position;
                        hover(window, cx);
                    }
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if cx.has_global::<Resting>() {
                    cx.remove_global::<Resting>();
                    release_pointer(window, cx);
                } else {
                    let wait = window.spawn(cx, async move |cx| loop {
                        cx.background_executor().timer(SCROLL_QUIET).await;
                        let scrolling = cx.update(|window, cx| {
                            let scrolling = cx.try_global::<LastScroll>().is_some_and(|l| l.0.elapsed() < SCROLL_QUIET);
                            if !scrolling {
                                release_pointer(window, cx);
                            }
                            scrolling
                        });
                        if !matches!(scrolling, Ok(true)) {
                            break;
                        }
                    });
                    cx.set_global(Settling { _wait: wait });
                }
            }
        }
    }
}

/// Repeated after every touch event, as each one makes GPUI drop its hover styles.
fn hover(window: &mut Window, cx: &mut App) {
    if let Some(position) = cx.try_global::<Resting>().filter(|r| r.hovering).map(|r| r.at) {
        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
    }
}

fn exit(window: &mut Window, cx: &mut App) {
    let position = window.mouse_position();
    window.dispatch_event(PlatformInput::MouseExited(MouseExitEvent { position, ..Default::default() }), cx);
}

/// Moves the pointer off the window once the fingers are done, so that nothing stays hovered.
/// A mouse used in the meantime keeps its place.
fn release_pointer(window: &mut Window, cx: &mut App) {
    if window.last_input_was_touch() {
        leave_window(window, cx);
    } else {
        allow_tooltips(true, cx);
    }
}

fn leave_window(window: &mut Window, cx: &mut App) {
    let position = point(px(-10_000.), px(-10_000.));
    window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
    allow_tooltips(true, cx);
}

/// Calls `f` for one-finger drags that start on `hitbox`, which then neither tap nor scroll.
/// Call while painting, for an element that stays in place during the drag.
pub fn on_drag(hitbox: Hitbox, window: &mut Window, f: impl Fn(&TouchDragEvent, &mut Window, &mut App) + 'static) {
    // GPUI hit-tests every phase at the drag's start, so the whole drag comes here
    window.on_mouse_event(move |ev: &TouchDragEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
            return;
        }
        if ev.phase == TouchPhase::Started {
            window.prevent_default();
        }
        cx.stop_propagation();
        f(ev, window, cx);
    });
}

/// Calls `f` when a finger rests on the parent element. The long press stays available to
/// others, such as the context menu.
pub fn long_press_area(f: impl Fn(&LongPressEvent, &mut Window, &mut App) + 'static) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |ev: &LongPressEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && ev.phase == TouchPhase::Started && !window.default_prevented() && hitbox.is_hovered(window) {
                    f(ev, window, cx);
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn menu_open(window: &Window) -> bool {
    window.context_stack().iter().any(|c| c.contains("PopupMenu"))
}

/// What touches need from a whole window; part of its root.
///
/// Lets only one menu be open at a time. Menus close on a mouse press outside them, which a long
/// press is not: while one is open, a long press is replayed as a right-click, closing it before
/// the next opens.
pub fn window_input() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, _, window, _| {
            window.on_mouse_event(|ev: &ScrollEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && ev.source == ScrollSource::Touch {
                    cx.set_global(LastScroll(Instant::now()));
                }
            });
            window.on_mouse_event(|ev: &LongPressEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || ev.phase != TouchPhase::Started || !menu_open(window) {
                    return;
                }
                window.prevent_default();
                cx.stop_propagation();
                let (button, position) = (MouseButton::Right, ev.start_position);
                window.defer(cx, move |window, cx| {
                    window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button, position, click_count: 1, ..Default::default() }), cx);
                    window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button, position, click_count: 1, ..Default::default() }), cx);
                });
            });
        },
    )
    .absolute()
    .size_0()
}

/// Keeps sideways swipes on the parent element from scrolling it: GPUI lists without a sideways
/// axis take them as vertical. For lists that cannot be given `restrict_scroll_to_axis`.
pub fn vertical_scroll_area() -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                let delta = ev.delta.pixel_delta(px(20.));
                if phase == DispatchPhase::Capture && ev.source == ScrollSource::Touch && delta.x != px(0.) && delta.y == px(0.) && hitbox.should_handle_scroll(window) {
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The touch drag being replayed as a mouse drag: how far the mouse is from the finger.
struct MouseDrag(Point<Pixels>);
impl Global for MouseDrag {}

/// Covers the parent element and turns one-finger drags on it into left-button mouse drags, for
/// handles that only know the mouse. With `snap`, the drag is shifted to begin on the parent's
/// leading edge along that axis, where a neighbouring handle can be thinner than a fingertip.
pub fn mouse_drag_area(snap: Option<Axis>) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            window.on_mouse_event(move |ev: &TouchDragEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                if ev.phase == TouchPhase::Started {
                    if !hitbox.is_hovered(window) {
                        return;
                    }
                    window.prevent_default();
                    let start = ev.start_position;
                    cx.set_global(MouseDrag(match snap {
                        Some(Axis::Horizontal) => point(bounds.left() - start.x, px(0.)),
                        Some(Axis::Vertical) => point(px(0.), bounds.top() - start.y),
                        None => point(px(0.), px(0.)),
                    }));
                }
                // GPUI hit-tests every phase at the drag's start, which a handle leaves as it
                // moves: whichever area hears the later phases first carries the drag on
                let Some(offset) = cx.try_global::<MouseDrag>().map(|d| d.0) else { return };
                cx.stop_propagation();
                if matches!(ev.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                    cx.remove_global::<MouseDrag>();
                }
                let position = ev.position + offset;
                let button = MouseButton::Left;
                let events = match ev.phase {
                    TouchPhase::Started => vec![
                        PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }),
                        PlatformInput::MouseDown(MouseDownEvent { button, position, click_count: 1, ..Default::default() }),
                    ],
                    TouchPhase::Moved => vec![PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: Some(button), ..Default::default() })],
                    TouchPhase::Ended | TouchPhase::Cancelled => vec![PlatformInput::MouseUp(MouseUpEvent { button, position, click_count: 1, ..Default::default() })],
                };
                // not from inside the dispatch of the touch itself
                window.defer(cx, move |window, cx| {
                    for ev in events {
                        window.dispatch_event(ev, cx);
                    }
                });
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Delivers touches on `window`; call once for every window opened.
pub fn attach(window: &Window, cx: &mut App) {
    #[cfg(target_os = "linux")]
    wayland::attach(window, cx);
    #[cfg(not(target_os = "linux"))]
    let _ = (window, cx);
}

/// Reads `wl_touch` on GPUI's own Wayland connection, through a separate event queue.
/// libwayland lets several threads read one connection, each dispatching its own queue.
#[cfg(target_os = "linux")]
mod wayland {
    use std::collections::HashMap;
    use std::io::Write as _;
    use std::os::unix::net::UnixStream;

    use futures::channel::mpsc::{unbounded, UnboundedSender};
    use futures::StreamExt as _;
    use gpui_kit::*;
    use raw_window_handle::{HasDisplayHandle as _, RawDisplayHandle, RawWindowHandle};
    use rustix::event::{poll, PollFd, PollFlags};
    use wayland_client::backend::{Backend, WaylandError};
    use wayland_client::protocol::{wl_registry, wl_seat, wl_touch};
    use wayland_client::{Connection, Dispatch, EventQueue, Proxy as _, QueueHandle, WEnum};

    use super::{Contact, Contacts};

    /// Touch input and the windows it can land on, by the address of their `wl_surface`.
    struct Touch {
        windows: HashMap<usize, AnyWindowHandle>,
    }
    impl Global for Touch {}

    pub fn attach(window: &Window, cx: &mut App) {
        // `Window` has its own `window_handle`, for GPUI's handle
        let Ok(RawWindowHandle::Wayland(surface)) = raw_window_handle::HasWindowHandle::window_handle(window).map(|h| h.as_raw()) else { return };
        let Ok(RawDisplayHandle::Wayland(display)) = window.display_handle().map(|h| h.as_raw()) else { return };
        if !cx.has_global::<Touch>() {
            cx.set_global(Touch { windows: HashMap::new() });
            // SAFETY: GPUI keeps its connection open for as long as the app runs, and the
            // thread using this one is joined before GPUI shuts down.
            let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
            if let Err(e) = listen(Connection::from_backend(backend), cx) {
                log::warn!("no touchscreen input: {e}");
            }
        }
        cx.global_mut::<Touch>().windows.insert(surface.surface.as_ptr() as usize, window.window_handle());
    }

    fn listen(conn: Connection, cx: &mut App) -> std::io::Result<()> {
        let (tx, mut rx) = unbounded::<(usize, Contact)>();
        let (mut stop, stopped) = UnixStream::pair()?;
        let queue = conn.new_event_queue::<Reader>();
        conn.display().get_registry(&queue.handle(), ());
        let reader = Reader { tx, seats: HashMap::new(), touched: Vec::new(), fingers: HashMap::new() };
        let thread = std::thread::Builder::new().name("wl-touch".into()).spawn(move || {
            if let Err(e) = read(&conn, queue, reader, &stopped) {
                log::warn!("touchscreen input stopped: {e}");
            }
        })?;
        let mut thread = Some(thread);
        cx.on_app_quit(move |_| {
            let _ = stop.write_all(&[0]);
            if let Some(t) = thread.take() {
                let _ = t.join();
            }
            async {}
        })
        .detach();
        cx.spawn(async move |cx| {
            let mut contacts: HashMap<usize, Contacts> = HashMap::new();
            while let Some((surface, contact)) = rx.next().await {
                let Some(window) = cx.update(|cx| cx.global::<Touch>().windows.get(&surface).copied()) else { continue };
                let events = contacts.entry(surface).or_default().feed(contact);
                let sent = window.update(cx, |_, window, cx| super::deliver(events, window, cx));
                if sent.is_err() {
                    // closed; a later window may get the same address
                    contacts.remove(&surface);
                    cx.update(|cx| {
                        let windows = &mut cx.global_mut::<Touch>().windows;
                        if windows.get(&surface) == Some(&window) {
                            windows.remove(&surface);
                        }
                    });
                }
            }
        })
        .detach();
        Ok(())
    }

    /// Dispatches touch events until `stopped` becomes readable or the connection breaks.
    fn read(conn: &Connection, mut queue: EventQueue<Reader>, mut reader: Reader, stopped: &UnixStream) -> Result<(), Box<dyn std::error::Error>> {
        loop {
            queue.dispatch_pending(&mut reader)?;
            conn.flush()?;
            let Some(guard) = queue.prepare_read() else { continue };
            let mut fds = [PollFd::from_borrowed_fd(guard.connection_fd(), PollFlags::IN), PollFd::new(stopped, PollFlags::IN)];
            match poll(&mut fds, None) {
                Ok(_) => {}
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => return Err(e.into()),
            }
            if !fds[1].revents().is_empty() {
                return Ok(());
            }
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e.into()),
            }
        }
    }

    struct Reader {
        tx: UnboundedSender<(usize, Contact)>,
        /// Touch device per seat (registry name); `None` while it has none.
        seats: HashMap<u32, (wl_seat::WlSeat, Option<wl_touch::WlTouch>)>,
        /// Surfaces with changes since the last frame event.
        touched: Vec<usize>,
        /// The surface each finger went down on: only the down event names it.
        fingers: HashMap<i32, usize>,
    }

    impl Reader {
        fn send(&mut self, surface: usize, contact: Contact) {
            if !self.touched.contains(&surface) {
                self.touched.push(surface);
            }
            let _ = self.tx.unbounded_send((surface, contact));
        }

        fn cancel(&mut self) {
            let mut surfaces: Vec<usize> = self.fingers.drain().map(|(_, s)| s).collect();
            surfaces.sort_unstable();
            surfaces.dedup();
            for s in surfaces {
                self.send(s, Contact::Cancel);
            }
            self.touched.clear();
        }
    }

    impl Dispatch<wl_registry::WlRegistry, ()> for Reader {
        fn event(this: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
            match event {
                wl_registry::Event::Global { name, interface, version } if interface == wl_seat::WlSeat::interface().name => {
                    // version 5 adds wl_seat.release; later ones add nothing used here
                    let seat = registry.bind::<wl_seat::WlSeat, _, _>(name, version.min(5), qh, name);
                    this.seats.insert(name, (seat, None));
                }
                wl_registry::Event::GlobalRemove { name } => {
                    if let Some((seat, touch)) = this.seats.remove(&name) {
                        if let Some(t) = touch {
                            release(&t);
                            this.cancel();
                        }
                        if seat.version() >= 5 {
                            seat.release();
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn release(touch: &wl_touch::WlTouch) {
        if touch.version() >= 3 {
            touch.release();
        }
    }

    impl Dispatch<wl_seat::WlSeat, u32> for Reader {
        fn event(this: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, name: &u32, _: &Connection, qh: &QueueHandle<Self>) {
            let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = event else { return };
            let Some((_, touch)) = this.seats.get_mut(name) else { return };
            // the capability comes and goes with the device (a dock, a detachable screen)
            if !caps.contains(wl_seat::Capability::Touch) {
                if let Some(t) = touch.take() {
                    release(&t);
                    this.cancel();
                }
            } else if touch.is_none() {
                *touch = Some(seat.get_touch(qh, ()));
                log::info!("touchscreen found");
            }
        }
    }

    impl Dispatch<wl_touch::WlTouch, ()> for Reader {
        fn event(this: &mut Self, _: &wl_touch::WlTouch, event: wl_touch::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
            let at = |x: f64, y: f64| point(px(x as f32), px(y as f32));
            match event {
                wl_touch::Event::Down { surface, id, x, y, .. } => {
                    let surface = surface.id().as_ptr() as usize;
                    this.fingers.insert(id, surface);
                    this.send(surface, Contact::Down { finger: id, at: at(x, y) });
                }
                wl_touch::Event::Motion { id, x, y, .. } => {
                    if let Some(&surface) = this.fingers.get(&id) {
                        this.send(surface, Contact::Move { finger: id, at: at(x, y) });
                    }
                }
                wl_touch::Event::Up { id, .. } => {
                    if let Some(surface) = this.fingers.remove(&id) {
                        this.send(surface, Contact::Up { finger: id });
                    }
                }
                wl_touch::Event::Frame => {
                    for surface in std::mem::take(&mut this.touched) {
                        let _ = this.tx.unbounded_send((surface, Contact::Frame));
                    }
                }
                wl_touch::Event::Cancel => this.cancel(),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    // no `gpui_kit::*` glob here: its `test` macro would shadow the built-in one
    use super::{Contact, Contacts};
    use gpui_kit::{point, px, PlatformInput, TouchPhase};

    fn down(finger: i32, x: f32) -> Contact {
        Contact::Down { finger, at: point(px(x), px(0.)) }
    }
    fn to(finger: i32, x: f32) -> Contact {
        Contact::Move { finger, at: point(px(x), px(0.)) }
    }

    /// `T<id>` touches and `P<delta>@<x>` pinches with the first letter of their phase.
    fn feed(c: &mut Contacts, contacts: &[Contact]) -> Vec<String> {
        let phase = |p: TouchPhase| format!("{p:?}")[..1].to_string();
        contacts
            .iter()
            .flat_map(|x| c.feed(*x))
            .map(|ev| match ev {
                PlatformInput::Touch(t) => format!("T{}{}", t.id.0, phase(t.phase)),
                PlatformInput::Pinch(p) => format!("P{:.2}@{:.0}{}", p.delta, f32::from(p.position.x), phase(p.phase)),
                _ => panic!("unexpected input"),
            })
            .collect()
    }

    #[test]
    fn one_finger_passes_through_with_fresh_ids() {
        let mut c = Contacts::default();
        assert_eq!(feed(&mut c, &[down(0, 0.), to(0, 5.), Contact::Frame, Contact::Up { finger: 0 }]), ["T0S", "T0M", "T0E"]);
        assert_eq!(feed(&mut c, &[down(0, 0.), Contact::Cancel]), ["T1S", "T1C"]);
    }

    #[test]
    fn second_finger_starts_a_pinch() {
        let mut c = Contacts::default();
        assert_eq!(feed(&mut c, &[down(0, 100.), down(1, 200.)]), ["T0S", "T0C", "P0.00@150S"]);
        assert_eq!(feed(&mut c, &[to(0, 50.), to(1, 250.), Contact::Frame, Contact::Frame]), ["P1.00@150M"], "one step per frame");
        assert_eq!(feed(&mut c, &[to(1, 150.), Contact::Frame]), ["P-0.50@100M"], "relative to the last step");
        assert_eq!(feed(&mut c, &[Contact::Up { finger: 1 }]), ["P0.00@100E"]);
        // the finger left over neither scrolls nor taps
        assert!(feed(&mut c, &[to(0, 0.), Contact::Up { finger: 0 }]).is_empty());
        assert_eq!(feed(&mut c, &[down(0, 0.)]), ["T1S"]);
    }

    #[test]
    fn a_third_finger_is_ignored() {
        let mut c = Contacts::default();
        feed(&mut c, &[down(0, 0.), down(1, 100.)]);
        assert!(feed(&mut c, &[down(2, 500.), to(2, 600.), Contact::Frame, Contact::Up { finger: 2 }]).is_empty());
        assert_eq!(feed(&mut c, &[to(1, 200.), Contact::Frame]), ["P1.00@100M"]);
    }
}
