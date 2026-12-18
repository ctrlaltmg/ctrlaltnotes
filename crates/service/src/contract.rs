// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! The command contract between the interface and the service: every command, every argument
//! it takes, and the argument's type. `dispatch` checks each call against it before doing
//! anything, so an unknown command, an unknown argument, a missing one or one of the wrong
//! type is refused in one place. The commands' own checks (lengths, ranges, ids that exist)
//! still apply after this. Tests keep this table, the dispatcher, the interface's calls and
//! the API reference in step.
use crate::ApiError;
use serde_json::{Map, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    /// any string
    Str,
    /// a 32-hex-character object id
    Id,
    Bool,
    Int,
    /// an array of ids
    Ids,
    /// an array of strings
    Strs,
    /// an array of `{path, text}` objects (`import_files`)
    Files,
}

impl Ty {
    pub fn name(self) -> &'static str {
        match self {
            Ty::Str => "string",
            Ty::Id => "id",
            Ty::Bool => "boolean",
            Ty::Int => "integer",
            Ty::Ids => "id[]",
            Ty::Strs => "string[]",
            Ty::Files => "{path,text}[]",
        }
    }

    fn accepts(self, v: &Value) -> bool {
        let id = |v: &Value| v.as_str().is_some_and(ctrlaltnotes_core::crypto::is_hex32);
        match self {
            Ty::Str => v.is_string(),
            Ty::Id => id(v),
            Ty::Bool => v.is_boolean(),
            Ty::Int => v.is_i64(),
            Ty::Ids => v.as_array().is_some_and(|a| a.iter().all(id)),
            Ty::Strs => v.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
            Ty::Files => v.as_array().is_some_and(|a| {
                a.iter().all(|f| {
                    f.as_object().is_some_and(|m| {
                        m.len() == 2
                            && m.get("path").is_some_and(Value::is_string)
                            && m.get("text").is_some_and(Value::is_string)
                    })
                })
            }),
        }
    }
}

pub struct Arg {
    pub name: &'static str,
    pub ty: Ty,
    pub required: bool,
}

pub struct Command {
    pub name: &'static str,
    pub args: &'static [Arg],
}

const fn req(name: &'static str, ty: Ty) -> Arg {
    Arg {
        name,
        ty,
        required: true,
    }
}
const fn opt(name: &'static str, ty: Ty) -> Arg {
    Arg {
        name,
        ty,
        required: false,
    }
}
const fn c(name: &'static str, args: &'static [Arg]) -> Command {
    Command { name, args }
}

use Ty::*;

pub const COMMANDS: &[Command] = &[
    c("status", &[]),
    c("touch", &[]),
    // the app is about to open a system sheet (picker, biometric prompt): not "leaving"
    c("system_sheet", &[opt("open", Bool)]),
    c("create_vault", &[req("password", Str)]),
    c("unlock", &[opt("password", Str), opt("recovery", Str)]),
    c("join_vault", &[req("kind", Str), req("password", Str)]),
    c("set_theme", &[req("theme", Str)]),
    c("set_language", &[req("language", Str)]),
    c("open_vault_folder", &[]),
    c("use_default_vault", &[]),
    c("lock", &[]),
    c("change_password", &[req("old", Str), req("new", Str)]),
    c("rotate_key", &[req("password", Str)]),
    c("tree", &[]),
    c("get_note", &[req("id", Id)]),
    c(
        "create_note",
        &[opt("title", Str), opt("body", Str), opt("parent", Id)],
    ),
    c("create_folder", &[opt("name", Str), opt("parent", Id)]),
    c(
        "update_note",
        &[req("id", Id), opt("title", Str), opt("body", Str)],
    ),
    c("rename_folder", &[req("id", Id), req("name", Str)]),
    c("move_item", &[req("id", Id), opt("parent", Id)]),
    c("delete_item", &[req("id", Id)]),
    c("search", &[req("query", Str)]),
    c(
        "set_note_flags",
        &[
            req("id", Id),
            opt("pinned", Bool),
            opt("favorite", Bool),
            opt("archived", Bool),
        ],
    ),
    c("archive", &[]),
    c("trash_item", &[req("id", Id)]),
    c("restore_item", &[req("id", Id)]),
    c("trash", &[]),
    c("delete_forever", &[req("id", Id)]),
    c("empty_trash", &[]),
    c("revisions", &[req("id", Id)]),
    c("get_revision", &[req("id", Id)]),
    c("restore_revision", &[req("id", Id)]),
    c(
        "add_attachment",
        &[req("note", Id), req("name", Str), req("data", Str)],
    ),
    c("attachments", &[req("note", Id)]),
    c("get_attachment", &[req("id", Id)]),
    // `name` is read by the desktop app only: the file name suggested in its save dialog
    c("save_attachment", &[req("id", Id), opt("name", Str)]),
    c("remove_attachment", &[req("id", Id)]),
    c("lock_note", &[req("id", Id), req("password", Str)]),
    c("open_note", &[req("id", Id), req("password", Str)]),
    c("close_note", &[req("id", Id)]),
    c("remove_note_lock", &[req("id", Id), req("password", Str)]),
    c("tags", &[]),
    c("tag_notes", &[req("tag", Str)]),
    c("backlinks", &[req("id", Id)]),
    c("resolve_link", &[req("title", Str)]),
    c("graph", &[]),
    c(
        "import_files",
        &[req("files", Files), opt("folder", Str), opt("into", Id)],
    ),
    c(
        "import_attachment",
        &[
            req("note", Id),
            req("name", Str),
            req("data", Str),
            req("links", Strs),
        ],
    ),
    c("sync_now", &[opt("auto", Bool)]),
    c("set_sync", &[req("kind", Str), opt("create", Bool)]),
    c("clear_sync", &[]),
    c("export_markdown", &[opt("ids", Ids)]),
    c("export_download", &[opt("ids", Ids)]),
    c(
        "set_settings",
        &[
            opt("auto_sync", Bool),
            opt("live_preview", Bool),
            opt("toolbar", Bool),
            opt("daily_note", Bool),
            opt("start_note", Str),
            opt("auto_lock", Int),
            opt("sync_interval", Int),
            opt("leave_lock", Int),
        ],
    ),
    c("quick_info", &[]),
    c(
        "quick_enroll",
        &[
            req("password", Str),
            req("cred_id", Str),
            req("rp_id", Str),
            req("salt", Str),
            req("secret", Str),
            opt("label", Str),
        ],
    ),
    c("quick_remove", &[]),
    c("unlock_quick", &[req("secret", Str)]),
    // Phones: fingerprint / face unlock through the operating system. The app shell answers
    // these itself (the secret never reaches the page); everywhere else they are refused.
    // `lang` only picks the words of the system prompt.
    c(
        "quick_enroll_device",
        &[req("password", Str), opt("label", Str), opt("lang", Str)],
    ),
    c("unlock_quick_device", &[opt("lang", Str)]),
    // Handwriting to text, on the device only: iPhone and iPad (Apple Vision) answer it in the
    // app shell; everywhere else it is refused (`status` says `ink_text`). `image` is a PNG
    // (standard base64) of the strokes; `lang` the UI's language, a hint for recognition.
    c("recognize_ink", &[req("image", Str), opt("lang", Str)]),
];

pub fn find(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.name == name)
}

/// Check one call against the contract. An optional argument may also be `null`.
pub fn check(cmd: &str, args: &Map<String, Value>) -> Result<(), ApiError> {
    let c = find(cmd).ok_or(ApiError::NotFound)?;
    let bad = |m: String| Err(ApiError::Bad(m));
    for (k, v) in args {
        match c.args.iter().find(|a| a.name == k) {
            None => return bad(format!("{cmd}: unknown argument")),
            Some(a) if v.is_null() && !a.required => {}
            Some(a) if !a.ty.accepts(v) => {
                return bad(format!("{cmd}: {} must be {}", a.name, a.ty.name()))
            }
            Some(_) => {}
        }
    }
    for a in c.args.iter().filter(|a| a.required) {
        if !args.contains_key(a.name) {
            return bad(format!("{cmd}: {} is required", a.name));
        }
    }
    Ok(())
}

/// The contract as JSON, for documentation and for type-checking the interface.
pub fn to_json() -> Value {
    Value::Array(
        COMMANDS
            .iter()
            .map(|c| {
                let args: Map<String, Value> = c
                    .args
                    .iter()
                    .map(|a| {
                        let t = if a.required {
                            a.ty.name().to_string()
                        } else {
                            format!("{}?", a.ty.name())
                        };
                        (a.name.to_string(), Value::String(t))
                    })
                    .collect();
                serde_json::json!({ "command": c.name, "args": args })
            })
            .collect(),
    )
}
