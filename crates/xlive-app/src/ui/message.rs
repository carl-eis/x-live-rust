//! Messages, questions and the name prompt, shown as sheets over the window.

use std::cell::RefCell;
use std::rc::Rc;

use slint::ComponentHandle as _;

use super::app::App;
use super::generated::{MessageDialog, NameDialog};

/// Gets `Some(yes)`, or `None` if the question was cancelled.
type Reply = Box<dyn FnOnce(Option<bool>)>;
/// What to do once a name is accepted.
type Next = Box<dyn FnOnce()>;
/// Says what to do next, or what is wrong with the name.
type Accept = Box<dyn Fn(&str) -> Result<Next, String>>;

/// What the open sheets are for.
#[derive(Default)]
pub(crate) struct Dialogs {
    reply: RefCell<Option<Reply>>,
    prompt: RefCell<Option<Accept>>,
}

/// Shows `text` with an OK button.
pub(crate) fn inform(app: &App, title: &str, text: &str) {
    show(app, title, text, None);
}

/// Asks a yes/no question. `yes` runs if the answer is yes; Escape counts as no.
pub(crate) fn ask(app: &App, title: &str, text: &str, yes: impl FnOnce() + 'static) {
    let reply = move |answer| {
        if answer == Some(true) {
            yes();
        }
    };
    show(app, title, text, Some(Box::new(reply)));
    set_buttons(app, "Yes", "No", false);
}

/// Asks a question with two named answers and Cancel. `answer` gets whether the first was chosen,
/// and doesn't run if the question is cancelled (also with Escape).
pub(crate) fn choose(
    app: &App,
    title: &str,
    text: &str,
    [first, second]: [&str; 2],
    answer: impl FnOnce(bool) + 'static,
) {
    let reply = move |reply: Option<bool>| {
        if let Some(first) = reply {
            answer(first);
        }
    };
    show(app, title, text, Some(Box::new(reply)));
    set_buttons(app, first, second, true);
}

fn set_buttons(app: &App, yes: &str, no: &str, can_cancel: bool) {
    if let Some(ui) = app.ui() {
        let dialog = ui.global::<MessageDialog>();
        dialog.set_yes_text(yes.into());
        dialog.set_no_text(no.into());
        dialog.set_can_cancel(can_cancel);
    }
}

fn show(app: &App, title: &str, text: &str, reply: Option<Reply>) {
    let Some(ui) = app.ui() else { return };
    let dialog = ui.global::<MessageDialog>();
    dialog.set_title(title.into());
    dialog.set_text(text.into());
    dialog.set_question(reply.is_some());
    dialog.set_can_cancel(false);
    *app.dialogs.reply.borrow_mut() = reply;
    dialog.set_open(true);
}

/// Asks for a name, without spaces at either end. The sheet stays open, with the reason, as long as
/// `check` refuses the name. Then `done` gets what `check` returned.
pub(crate) fn ask_name<T: 'static>(
    app: &App,
    title: &str,
    text: &str,
    value: &str,
    check: impl Fn(&str) -> Result<T, String> + 'static,
    done: impl Fn(T) + 'static,
) {
    let Some(ui) = app.ui() else { return };
    let done = Rc::new(done);
    let accept = move |text: &str| {
        let name = check(text.trim())?;
        let done = done.clone();
        Ok(Box::new(move || done(name)) as Next)
    };
    *app.dialogs.prompt.borrow_mut() = Some(Box::new(accept));
    let dialog = ui.global::<NameDialog>();
    dialog.set_title(title.into());
    dialog.set_text(text.into());
    dialog.set_value(value.into());
    dialog.set_error("".into());
    dialog.set_open(true);
}

/// Wires the sheets' buttons. Called once.
pub(crate) fn connect(app: &Rc<App>) {
    let Some(ui) = app.ui() else { return };
    let me = Rc::downgrade(app);
    ui.global::<MessageDialog>().on_answer(move |answer| {
        let Some(app) = me.upgrade() else { return };
        if let Some(ui) = app.ui() {
            ui.global::<MessageDialog>().set_open(false);
        }
        // Taken out first, because the reply may show the next message.
        let reply = app.dialogs.reply.borrow_mut().take();
        if let Some(reply) = reply {
            reply((answer >= 0).then_some(answer > 0));
        }
    });

    let me = Rc::downgrade(app);
    ui.global::<NameDialog>().on_ok(move || {
        let Some(app) = me.upgrade() else { return };
        let Some(ui) = app.ui() else { return };
        let dialog = ui.global::<NameDialog>();
        let result = match &*app.dialogs.prompt.borrow() {
            Some(accept) => accept(&dialog.get_value()),
            None => return,
        };
        match result {
            Ok(next) => {
                close_prompt(&app);
                next();
            }
            Err(reason) => dialog.set_error(reason.into()),
        }
    });
    let me = Rc::downgrade(app);
    ui.global::<NameDialog>().on_cancel(move || {
        if let Some(app) = me.upgrade() {
            close_prompt(&app);
        }
    });
}

fn close_prompt(app: &App) {
    app.dialogs.prompt.borrow_mut().take();
    if let Some(ui) = app.ui() {
        ui.global::<NameDialog>().set_open(false);
    }
}
