//! Tasks: a flow of dialogs written as one `async` block, each dialog's
//! answer awaited where it is needed.

use saudade::mock::MockBackend;
use saudade::{
    Button, CloseOutcome, Column, DialogFrame, Event, Label, NamedKey, Point, Rect, Row, Shared,
    WidgetExt, channel, clone, close_window, dialogs, hint, next_frame, shared, sleep, spawn,
};

fn press(backend: &MockBackend, root: &mut Column, key: NamedKey) {
    let key = saudade::Key::Named(key);
    let modifiers = saudade::Modifiers::default();
    backend.dispatch(root, &Event::KeyDown { key, modifiers });
    backend.dispatch(root, &Event::KeyUp { key, modifiers });
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Close {
    Save,
    Discard,
}

#[test]
fn a_task_awaits_one_dialog_after_another() {
    let log: Shared<Vec<String>> = shared(Vec::new());
    let backend = MockBackend::new(400, 300);
    let mut root = Column::new();

    spawn(saudade::clone!(log, async move {
        let choice = dialogs::show_choice("Quit", "Save the changes?")
            .with_choice(Close::Save, "&Save")
            .with_choice(Close::Discard, "Do&n't Save")
            .await;
        log.update(move |l| l.push(format!("{choice:?}")));
        let name = dialogs::show_dialog(
            "Name",
            DialogFrame::submit(Label::fit("Name it."), |_| Ok("draft".to_string())),
        )
        .await;
        log.update(move |l| l.push(format!("{name:?}")));
        let outcome = dialogs::show_info("Done", "All saved.").await;
        log.update(move |l| l.push(format!("{outcome:?}")));
        close_window();
    }));
    backend.render(&mut root);
    assert_eq!(
        backend.dialogs()[0].title,
        "Quit",
        "the task asked for the box"
    );

    assert!(backend.click_dialog_button(&mut root, "Don't Save"));
    assert_eq!(log.get(), ["Some(Discard)"]);
    backend.render(&mut root);
    assert_eq!(backend.dialogs()[0].title, "Name");

    assert!(backend.click_dialog_button(&mut root, "OK"));
    assert_eq!(log.get(), ["Some(Discard)", "Some(\"draft\")"]);
    backend.render(&mut root);
    assert_eq!(backend.dialogs()[0].title, "Done");

    press(&backend, &mut root, NamedKey::Enter);
    assert_eq!(
        log.get(),
        [
            "Some(Discard)",
            "Some(\"draft\")",
            &format!("{:?}", CloseOutcome::Dismissed)
        ]
    );
    assert!(backend.dialogs().is_empty());
}

#[test]
fn a_cancelled_dialog_resolves_to_none_and_close_window_closes() {
    let log: Shared<Vec<String>> = shared(Vec::new());
    let backend = MockBackend::new(400, 300);
    let mut root = Column::new();
    spawn(saudade::clone!(log, async move {
        let choice = dialogs::show_choice::<Close>("Quit", "Save the changes?")
            .with_choice(Close::Save, "&Save")
            .await;
        log.update(move |l| l.push(format!("{choice:?}")));
        if choice.is_none() {
            close_window();
        }
    }));
    backend.render(&mut root);
    let outcome = backend.dispatch(
        &mut root,
        &Event::KeyDown {
            key: saudade::Key::Named(NamedKey::Escape),
            modifiers: Default::default(),
        },
    );
    assert_eq!(log.get(), ["None"]);
    assert!(outcome.close_requested, "close_window closes the window");
}

#[test]
fn next_frame_waits_for_the_window_to_be_painted() {
    let steps = shared(0);
    let backend = MockBackend::new(200, 100);
    let mut root = Column::new();
    spawn(saudade::clone!(steps, async move {
        steps.set(1);
        next_frame().await;
        steps.set(2);
    }));
    backend.dispatch(&mut root, &Event::Tick);
    assert_eq!(steps.get(), 1, "the task waits for a frame");
    backend.dispatch(&mut root, &Event::Tick);
    assert_eq!(steps.get(), 1, "an event is no frame");
    backend.render(&mut root);
    backend.dispatch(&mut root, &Event::Tick);
    assert_eq!(steps.get(), 2, "after the frame, it goes on");
}

/// A task that sleeps goes on once its time is up, and not before.
#[test]
fn a_task_sleeps_as_long_as_it_says() {
    let done = shared(false);
    let mut root = Column::new().add(Label::fit(""));
    let backend = MockBackend::new(100, 40);
    backend.render(&mut root);
    spawn(clone!(done, async move {
        sleep(std::time::Duration::from_secs(2)).await;
        done.set(true);
    }));
    backend.dispatch(&mut root, &Event::Tick);
    assert!(!done.get());
    backend.advance(&mut root, std::time::Duration::from_secs(1));
    assert!(!done.get(), "half way");
    backend.advance(&mut root, std::time::Duration::from_secs(1));
    assert!(done.get());
}

/// What another thread sends reaches the task receiving, in order, and the
/// receiving ends once every sender is gone.
#[test]
fn a_channel_hands_a_threads_results_to_a_task() {
    let got = shared(Vec::new());
    let ended = shared(false);
    let (tx, mut rx) = channel::<u32>();
    let mut root = Column::new().add(Label::fit(""));
    let backend = MockBackend::new(100, 40);
    backend.render(&mut root);
    spawn(clone!(got, ended, async move {
        while let Some(n) = rx.recv().await {
            got.update(move |g| g.push(n));
        }
        ended.set(true);
    }));
    std::thread::spawn(move || {
        for n in 1..=3 {
            tx.send(n).unwrap();
        }
    })
    .join()
    .unwrap();
    backend.dispatch(&mut root, &Event::Tick);
    assert_eq!(got.get(), [1, 2, 3]);
    assert!(ended.get());
}

/// A widget says its hint while the pointer is over it.
#[test]
fn the_hint_is_the_one_under_the_pointer() {
    let buttons = Row::new()
        .add(Button::new(Rect::sized(60, 20), "New").with_hint("Start anew"))
        .add(Button::new(Rect::sized(60, 20), "Open").with_hint("Open a file"));
    let status = Label::from(|| hint().unwrap_or_default()).shared();
    let mut root = Column::new().add(buttons).add(status.clone());
    let backend = MockBackend::new(200, 60);
    backend.render(&mut root);
    let to = |x| Event::PointerMove {
        pos: Point::new(x, 10),
    };
    backend.dispatch(&mut root, &to(10));
    assert_eq!(hint().as_deref(), Some("Start anew"));
    backend.dispatch(&mut root, &to(70));
    assert_eq!(hint().as_deref(), Some("Open a file"));
    assert_eq!(status.with(|s| s.text().to_string()), "Open a file");
    backend.dispatch(&mut root, &to(190));
    assert_eq!(hint(), None);
}
