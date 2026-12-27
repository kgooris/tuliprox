//! A question on top of the page, with the `<dialog>` of the browser: focus stays inside and Esc closes it.

use web_sys::HtmlDialogElement;
use yew::prelude::*;

#[derive(Properties, PartialEq)]
pub struct ModalProps {
    pub title: AttrValue,
    #[prop_or_default]
    pub wide: bool,
    pub on_close: Callback<()>,
    /// the buttons at the bottom
    pub actions: Html,
    /// Enter in a field
    #[prop_or_default]
    pub on_submit: Option<Callback<()>>,
    pub children: Children,
}

#[component]
pub fn Modal(props: &ModalProps) -> Html {
    let dialog = use_node_ref();
    {
        let dialog = dialog.clone();
        use_effect_with((), move |()| {
            if let Some(dialog) = dialog.cast::<HtmlDialogElement>() {
                let _ = dialog.show_modal();
            }
        });
    }
    // Esc
    let oncancel = {
        let on_close = props.on_close.clone();
        Callback::from(move |e: Event| {
            e.prevent_default();
            on_close.emit(());
        })
    };
    let onsubmit = {
        let on_submit = props.on_submit.clone();
        Callback::from(move |e: SubmitEvent| {
            e.prevent_default();
            if let Some(submit) = &on_submit {
                submit.emit(());
            }
        })
    };
    html! {
        <dialog ref={dialog} class={classes!("tp__wiz-dialog", props.wide.then_some("wide"))} aria-label={props.title.clone()} {oncancel}>
            <form {onsubmit}>
                <h2>{ props.title.clone() }</h2>
                <div class="body">{ for props.children.iter() }</div>
                <div class="actions">{ props.actions.clone() }</div>
            </form>
        </dialog>
    }
}
