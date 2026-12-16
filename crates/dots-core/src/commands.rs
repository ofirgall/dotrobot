//! The v1 top-level command list and the per-command JSON Schemas (`schemas/`).

use serde_json::{Value, json};

use crate::report::{SCHEMA_VERSION, schema_id};

/// Every top-level command, in `cli-surface` order.
pub const COMMANDS: &[&str] = &[
    "init",
    "apply",
    "plan",
    "status",
    "outdated",
    "why",
    "which",
    "bins",
    "doctor",
    "facts",
    "ui",
    "web",
    "upgrade",
    "pin",
    "unpin",
    "remove",
    "migrate",
    "add",
    "search",
    "sources",
    "pull",
    "eject",
    "uneject",
    "todo",
    "adopt",
    "try",
    "use",
    "roots",
    "diff",
    "log",
    "verify",
    "watch",
    "restore",
    "config",
    "questions",
    "show",
    "override",
    "edit",
    "skill",
    "lint",
    "lock",
    "completions",
];

/// Pseudo-command for usage errors where no command could be recognised (`dots/usage@1`).
pub const USAGE: &str = "usage";

/// Every command that has a schema file: the real commands plus `usage`.
pub fn schema_commands() -> impl Iterator<Item = &'static str> {
    COMMANDS.iter().copied().chain(std::iter::once(USAGE))
}

pub fn schema_file_name(command: &str) -> String {
    format!("dots-{command}.schema.json")
}

/// JSON Schema for one command's envelope. `data` is open until the command is implemented;
/// later waves tighten it (additive changes do not bump the version).
pub fn schema_for(command: &str) -> Value {
    let diagnostic = json!({
        "type": "object",
        "required": ["code", "message", "hint", "provenance"],
        "properties": {
            "code": { "type": "string", "pattern": "^[a-z][a-z0-9]*(-[a-z0-9]+)*$" },
            "message": { "type": "string" },
            "hint": { "type": "string" },
            "provenance": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["source"],
                    "properties": {
                        "source": { "type": "string" },
                        "file": { "type": ["string", "null"] },
                        "line": { "type": ["integer", "null"] },
                        "col": { "type": ["integer", "null"] }
                    }
                }
            }
        }
    });
    let data = match command {
        "facts" => facts_data_schema(),
        "todo" => todo_data_schema(),
        "why" => why_data_schema(),
        "lint" => lint_data_schema(),
        "init" => init_data_schema(),
        "plan" => plan_data_schema(),
        "apply" => apply_data_schema(),
        "status" => status_data_schema(),
        "outdated" => outdated_data_schema(),
        "bins" => bins_data_schema(),
        "which" => which_data_schema(),
        "log" => log_data_schema(),
        "doctor" => doctor_data_schema(),
        "config" => config_data_schema(),
        "questions" => questions_data_schema(),
        "show" => show_data_schema(),
        "override" => override_data_schema(),
        "edit" => edit_data_schema(),
        "upgrade" => upgrade_data_schema(),
        "pin" | "unpin" => pin_data_schema(),
        "lock" => lock_data_schema(),
        "verify" => verify_data_schema(),
        "watch" => watch_data_schema(),
        "migrate" => migrate_data_schema(),
        "adopt" => adopt_data_schema(),
        "use" | "try" => use_data_schema(command == "try"),
        "roots" => roots_data_schema(),
        "diff" => diff_data_schema(),
        "search" => search_data_schema(),
        "add" => add_data_schema(),
        "sources" => sources_data_schema(),
        "pull" => pull_data_schema(),
        "eject" | "uneject" => eject_data_schema(command == "uneject"),
        "skill" => skill_data_schema(),
        _ => json!({ "type": "object" }),
    };
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": format!("https://dots.dev/schemas/dots-{command}.schema.json"),
        "title": format!("dots {command} --json (schema version {SCHEMA_VERSION})"),
        "type": "object",
        "required": ["schema", "ok", "data", "warnings", "errors"],
        "properties": {
            "schema": { "const": schema_id(command) },
            "ok": { "type": "boolean" },
            "data": data,
            "warnings": { "type": "array", "items": diagnostic },
            "errors": { "type": "array", "items": diagnostic }
        }
    })
}

/// `dots facts` data: every fact with its source, the platform chain, the arch and the tags.
fn facts_data_schema() -> Value {
    json!({
        "type": "object",
        "required": ["facts", "platform_chain", "arch", "tags", "skipped"],
        "properties": {
            "skipped": {
                "description": "The bundles and packages the repo defines that do not apply on this machine, with the plain-language reason.",
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["kind", "name", "reason"],
                    "properties": {
                        "kind": { "enum": ["bundle", "package"] },
                        "name": { "type": "string" },
                        "reason": { "type": "string" }
                    }
                }
            },
            "facts": {
                "type": "object",
                "additionalProperties": {
                    "type": "object",
                    "required": ["value", "source"],
                    "properties": {
                        "value": { "type": ["string", "boolean", "number"] },
                        "source": { "enum": ["detected", "overridden", "declared"] },
                        "detail": { "type": "string" }
                    }
                }
            },
            "platform_chain": { "type": "array", "items": { "type": "string" } },
            "arch": { "type": "string" },
            "tags": { "type": "array", "items": { "type": "string" } }
        }
    })
}

/// `dots todo` data. The list has `pending`, `actions` and `settings`; `show`, `done`, `skip` and
/// `reopen` return one action; `check` returns what it closed. Every action carries its markdown
/// `body`, so the whole list can be read in one call.
fn todo_data_schema() -> Value {
    let nullable_str = json!({ "type": ["string", "null"] });
    let action = json!({
        "type": "object",
        "required": ["id", "package", "title", "status", "revision", "after", "check",
                     "requires", "interactive", "at", "note", "body"],
        "properties": {
            "id": { "type": "string" },
            "package": { "type": "string" },
            "title": { "type": "string" },
            "status": { "enum": ["pending", "done", "skipped", "auto"] },
            "revision": { "type": "integer", "minimum": 0 },
            "after": { "type": "string" },
            "check": { "type": "boolean" },
            "requires": { "type": "array", "items": { "type": "string" } },
            "interactive": { "type": "boolean" },
            "at": nullable_str,
            "note": nullable_str,
            "body": { "type": "string", "description": "The markdown without its front matter." }
        }
    });
    json!({
        "type": "object",
        "properties": {
            "pending": { "type": "integer", "minimum": 0 },
            "actions": { "type": "array", "items": action },
            "settings": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "reason"],
                    "properties": {
                        "package": { "type": "string" },
                        "reason": { "type": "string" }
                    }
                }
            },
            "checked": { "type": "integer", "minimum": 0 },
            "closed": { "type": "array", "items": { "type": "string" } },
            "reopened": { "type": "array", "items": { "type": "string" } },
            "not_yet": { "type": "array", "items": { "type": "string" } }
        }
    })
}

/// `dots why` data: the package's state, every inclusion path, the provider decision and the
/// version constraints with their sources.
fn why_data_schema() -> Value {
    let step = json!({
        "type": "object",
        "required": ["kind", "label"],
        "properties": {
            "kind": { "enum": ["machine", "bundle", "package", "requires", "bootstrap"] },
            "label": { "type": "string" },
            "name": { "type": "string" },
            "version": { "type": "string" },
            "file": { "description": "A bundle step's real file in the repo, categories included.", "type": "string" }
        }
    });
    let path = json!({
        "type": "object",
        "required": ["text", "active", "steps", "conditions"],
        "properties": {
            "text": { "type": "string" },
            "active": { "type": "boolean" },
            "steps": { "type": "array", "items": step },
            "conditions": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["on", "when", "result"],
                    "properties": {
                        "on": { "type": "string" },
                        "when": { "type": "string" },
                        "result": { "type": "boolean" }
                    }
                }
            }
        }
    });
    let candidate = json!({
        "type": "object",
        "required": ["id", "outcome"],
        "properties": {
            "id": { "type": "string" },
            "outcome": { "enum": ["chosen", "standby", "skipped"] },
            "skip": { "enum": ["when-false", "unavailable", "needs-root", "cannot-satisfy", "bootstrap"] },
            "reason": { "type": "string" },
            "installed": { "type": ["string", "null"] }
        }
    });
    let provider = json!({
        "type": ["object", "null"],
        "required": ["chosen", "ranking", "candidates", "reasons"],
        "properties": {
            "chosen": {
                "type": ["object", "null"],
                "required": ["id", "name", "sticky"],
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "sticky": { "type": "boolean" },
                    "bootstrap": { "type": ["string", "null"] }
                }
            },
            "ranking": { "type": "string" },
            "candidates": { "type": "array", "items": candidate },
            "reasons": { "type": "array", "items": { "type": "string" } },
            "hint": { "type": ["string", "null"] }
        }
    });
    json!({
        "type": "object",
        "required": ["package", "status", "paths", "provider", "constraints"],
        "properties": {
            "package": { "type": "string" },
            "file": { "description": "The package's real `package.toml` in the repo, categories included.", "type": "string" },
            "status": { "enum": ["active", "inert", "excluded", "replaced", "not-included"] },
            "condition": { "type": "string" },
            "replaced_by": { "type": "string" },
            "patches": patched_schema(),
            "skills_held": held_skills_schema(),
            "paths": { "type": "array", "items": path },
            "provider": provider,
            "constraints": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["spec", "source", "file"],
                    "properties": {
                        "spec": { "type": "string" },
                        "source": { "enum": ["own", "requires", "override"] },
                        "from": { "type": ["string", "null"] },
                        "file": { "type": "string" }
                    }
                }
            }
        }
    })
}

/// The files that `*.patch` layers change (`patched` on `plan` and `apply`, `patches` on `why`).
/// Absent when no active file has a patch.
fn patched_schema() -> Value {
    json!({
        "description": "Files that `*.patch` layers change: the package, the destination and the patches, lowest scope first. Absent when there are none.",
        "type": "array",
        "items": {
            "type": "object",
            "required": ["package", "dst", "patches"],
            "properties": {
                "package": { "type": "string" },
                "dst": { "type": "string" },
                "patches": { "type": "array", "items": { "type": "string" } }
            }
        }
    })
}

/// The skills a command shows before they are accepted (`add`, `pull`, `try`, `skill accept`):
/// each with its hash, final frontmatter, files with text, how it compares with what was in force
/// and whether an acceptance is in force after the command.
pub fn skills_schema() -> Value {
    let nullable_str = json!({ "type": ["string", "null"] });
    json!({
        "description": "Agent skills from a followed or copied source: read them here before passing `--accept-skills`. Absent keys of a failed command are an empty list.",
        "type": "array",
        "items": {
            "type": "object",
            "required": [
                "item", "kind", "source", "package", "name", "rev", "sha256", "detail", "agents",
                "frontmatter", "frontmatter_outside", "files", "platforms", "renders", "replaces",
                "change", "accepted", "reason", "diff", "hidden"
            ],
            "properties": {
                "item": { "description": "`<alias>:<package>/<skill>`, or `<alias>:<package>/files:<dst>`.", "type": "string" },
                "kind": { "enum": ["skill", "files"] },
                "source": { "type": "string" },
                "package": { "type": "string" },
                "name": { "type": "string" },
                "rev": { "type": "string" },
                "sha256": { "description": "The hash `--accept-skills` records; null when the content could not be read.", "type": ["string", "null"] },
                "detail": { "description": "Why it could not be read.", "type": ["string", "null"] },
                "agents": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["agent", "dir", "detected"],
                        "properties": {
                            "agent": { "type": "string" },
                            "dir": { "type": "string" },
                            "detected": { "type": "boolean" }
                        }
                    }
                },
                "frontmatter": { "description": "What SKILL.md will say once installed, with the package's, the platforms' and your overrides' edits applied; null when it does not render here.", "type": ["object", "null"] },
                "frontmatter_outside": { "description": "Keys of `frontmatter` that SKILL.md itself does not have.", "type": "array", "items": { "type": "string" } },
                "files": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["path", "exec", "sha256", "bytes", "lines", "text", "truncated"],
                        "properties": {
                            "path": { "type": "string" },
                            "exec": { "type": "boolean" },
                            "sha256": { "type": "string" },
                            "bytes": { "type": "integer", "minimum": 0 },
                            "lines": { "type": ["integer", "null"], "minimum": 0 },
                            "text": { "description": "The text, for a skill that has to be decided on; null for one already accepted or not text.", "type": ["string", "null"] },
                            "truncated": { "type": "boolean" }
                        }
                    }
                },
                "platforms": { "description": "What the source declares for each platform.", "type": "object" },
                "renders": { "description": "Its hash covers more of the package than its own files (directives, settings).", "type": "boolean" },
                "replaces": { "description": "Directories already holding something with this name that dots does not own.", "type": "array", "items": { "type": "string" } },
                "hidden": {
                    "description": "Characters in what the skill shows (a file, a file name, the declaration, the frontmatter) that a reader cannot see or a terminal acts on: zero-width, Unicode tags, controls. Ordinary emoji are left out. A skill with any needs a careful read.",
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["place", "line", "count", "chars"],
                        "properties": {
                            "place": { "type": "string" },
                            "line": { "type": "integer", "minimum": 0 },
                            "count": { "type": "integer", "minimum": 1 },
                            "chars": { "type": "array", "items": { "type": "string" } }
                        }
                    }
                },
                "change": { "enum": ["new", "changed", "unchanged"] },
                "accepted": { "description": "An acceptance for exactly this content is in force after the command.", "type": "boolean" },
                "reason": {
                    "description": "Why it is not accepted.",
                    "enum": [
                        null, "dry-run", "not-asked", "no-terminal", "declined", "not-accepted",
                        "blocked-by-policy", "unreadable"
                    ]
                },
                "diff": {
                    "description": "A changed skill: what changed since the accepted content, when that content could be read again.",
                    "type": ["object", "null"],
                    "properties": {
                        "from_rev": { "type": "string" },
                        "files": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["path", "diff"],
                                "properties": { "path": { "type": "string" }, "diff": { "type": "string" } }
                            }
                        },
                        "declaration": nullable_str
                    }
                }
            }
        }
    })
}

/// `dots skill` data: `install` and `list` as before, and for `accept` the skills shown and
/// accepted.
fn skill_data_schema() -> Value {
    json!({
        "type": "object",
        "properties": { "action": { "enum": ["install", "list", "accept"] } },
        "if": { "properties": { "action": { "const": "accept" } }, "required": ["action"] },
        "then": {
            "required": ["dry_run", "applied", "accepted", "held", "files", "skills"],
            "properties": {
                "dry_run": { "type": "boolean" },
                "applied": { "type": "boolean" },
                "accepted": { "type": "array", "items": { "type": "string" } },
                "held": held_skills_schema(),
                "files": { "type": "array", "items": { "type": "string" } },
                "skills": skills_schema()
            }
        }
    })
}

/// A followed skill (or file into an agent's skills directory) that is not placed: `held_skills`
/// on `plan` and `apply`, `skills_held` on `why`, `held` on a `status` item. Absent when none is.
fn held_skill_schema() -> Value {
    json!({
        "type": "object",
        "required": ["item", "kind", "source", "package", "name", "reason", "sha256", "accept"],
        "properties": {
            "item": { "description": "`<alias>:<package>/<skill>`, or `<alias>:<package>/files:<dst>` for a file.", "type": "string" },
            "kind": { "enum": ["skill", "files"] },
            "source": { "description": "The `[[upstream]]` alias.", "type": "string" },
            "package": { "type": "string" },
            "name": { "type": "string" },
            "reason": { "enum": ["not-accepted", "changed", "blocked-by-policy"] },
            "detail": { "description": "When the content could not be read: what went wrong.", "type": ["string", "null"] },
            "sha256": { "description": "The hash of the content that is held back; what `dots skill accept` records. null when it could not be read.", "type": ["string", "null"] },
            "accepted_sha256": { "description": "The hash recorded in dots.lock, for `changed`.", "type": ["string", "null"] },
            "accept": { "description": "The command that accepts it.", "type": "string" }
        }
    })
}

fn held_skills_schema() -> Value {
    json!({
        "description": "Followed skills that are not placed, with why. Absent when none is held.",
        "type": "array",
        "items": held_skill_schema()
    })
}

/// `dots init` data: where the repo is, what was written and the answers recorded.
fn init_data_schema() -> Value {
    let strings = json!({ "type": "array", "items": { "type": "string" } });
    let full = json!({
        "type": "object",
        "required": ["root", "created", "files", "cloned_from", "machine_config",
                     "profile", "bundles", "tags", "settings"],
        "properties": {
            "root": { "type": "string" },
            "created": { "type": "boolean" },
            "files": strings,
            "cloned_from": { "type": ["string", "null"] },
            "machine_config": { "type": "string" },
            "profile": { "type": ["string", "null"] },
            "bundles": strings,
            "tags": strings,
            "settings": { "type": "object", "additionalProperties": { "type": "object" } }
        }
    });
    // A failed init reports an empty object.
    json!({ "anyOf": [{ "type": "object", "maxProperties": 0 }, full] })
}

/// `dots adopt` data. Files report where the edit went; a system setting reports its package and
/// value. `changed: false` means the file already matched.
fn adopt_data_schema() -> Value {
    json!({
        "type": "object",
        "required": ["changed"],
        "properties": {
            "dst": { "type": "string" },
            "setting": { "type": "string" },
            "package": { "type": "string" },
            "changed": { "type": "boolean" },
            "mode": { "enum": ["copy", "render", "inject"] },
            "method": { "enum": ["none", "copy", "inject", "text-merge", "structural", "patch"] },
            "target": { "type": ["string", "null"] },
            "layer": { "type": ["string", "null"] },
            "created": { "type": "boolean" },
            "keys": { "type": "array", "items": { "type": "string" } },
            "notes": { "type": "array", "items": { "type": "string" } },
            "value": {}
        }
    })
}

/// The `review` object that `dots add` and `dots pull` carry in their data (`data.review`,
/// one per source): the code that will run, what changed since this machine last reviewed it,
/// and what the source's policies did to it. Written by `dots_review::Review::to_json`.
pub fn review_schema() -> Value {
    let key_list = json!({ "type": "array", "items": { "type": "string" } });
    json!({
        "type": "object",
        "required": [
            "source", "rev", "previous_rev", "policy", "packages", "complete",
            "needs_confirmation", "summary", "items", "removed", "blocked_packages",
            "unread_plugins"
        ],
        "properties": {
            "source": { "type": "string" },
            "rev": { "type": "string", "pattern": "^[0-9a-f]{40}$" },
            "previous_rev": { "type": ["string", "null"] },
            "policy": {
                "type": "object",
                "required": ["trust", "scripts"],
                "properties": {
                    "trust": { "enum": ["review", "trusted"] },
                    "scripts": { "enum": ["allow", "deny"] }
                }
            },
            "packages": key_list,
            "complete": { "type": "boolean" },
            "needs_confirmation": { "type": "boolean" },
            "summary": {
                "type": "object",
                "required": ["new", "changed", "unchanged", "removed", "blocked", "lines"],
                "properties": {
                    "new": { "type": "integer", "minimum": 0 },
                    "changed": { "type": "integer", "minimum": 0 },
                    "unchanged": { "type": "integer", "minimum": 0 },
                    "removed": { "type": "integer", "minimum": 0 },
                    "blocked": { "type": "integer", "minimum": 0 },
                    "lines": { "type": "integer", "minimum": 0 }
                }
            },
            "items": { "type": "array", "items": review_item_schema() },
            "removed": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["key", "kind", "package", "path", "lines", "sha256"],
                    "properties": {
                        "key": { "type": "string" },
                        "kind": { "type": "string" },
                        "package": { "type": ["string", "null"] },
                        "path": { "type": "string" },
                        "lines": { "type": "integer", "minimum": 0 },
                        "sha256": { "type": "string" }
                    }
                }
            },
            "blocked_packages": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "because"],
                    "properties": {
                        "package": { "type": "string" },
                        "because": key_list
                    }
                }
            },
            "unread_plugins": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "provider", "reason"],
                    "properties": {
                        "package": { "type": "string" },
                        "provider": { "type": "string" },
                        "reason": { "type": "string" }
                    }
                }
            }
        }
    })
}

/// One piece of code in [`review_schema`].
fn review_item_schema() -> Value {
    let key_list = json!({ "type": "array", "items": { "type": "string" } });
    let diff_line = json!({
        "type": "object",
        "required": ["tag", "text"],
        "properties": {
            "tag": { "enum": ["+", "-", " ", "@"] },
            "text": { "type": "string" }
        }
    });
    let mut props = serde_json::Map::new();
    props.insert("key".into(), json!({ "type": "string" }));
    props.insert(
        "kind".into(),
        json!({ "enum": [
        "script", "fetch", "hook", "check", "provider", "build",
        "env-source", "render", "bin", "skill", "service", "agent-config", "plugin"
    ] }),
    );
    props.insert("package".into(), json!({ "type": ["string", "null"] }));
    props.insert("used_by".into(), key_list);
    props.insert("path".into(), json!({ "type": "string" }));
    props.insert("label".into(), json!({ "type": "string" }));
    props.insert("origin".into(), json!({ "enum": ["inline", "file"] }));
    props.insert("lines".into(), json!({ "type": "integer", "minimum": 0 }));
    props.insert(
        "sha256".into(),
        json!({ "type": "string", "pattern": "^sha256:[0-9a-f]{64}$" }),
    );
    props.insert(
        "change".into(),
        json!({ "enum": ["new", "changed", "unchanged"] }),
    );
    props.insert("blocked".into(), json!({ "type": "boolean" }));
    props.insert(
        "previous".into(),
        json!({
            "type": ["object", "null"],
            "properties": {
                "lines": { "type": "integer", "minimum": 0 },
                "sha256": { "type": "string" }
            }
        }),
    );
    props.insert(
        "diff".into(),
        json!({ "type": ["array", "null"], "items": diff_line }),
    );
    props.insert("text".into(), json!({ "type": ["string", "null"] }));
    props.insert("truncated".into(), json!({ "type": "boolean" }));
    props.insert(
        "hidden".into(),
        json!({
            "description": "Characters in the path, label or text that a reader cannot see or a terminal acts on (zero-width, tags, controls); ordinary emoji are left out.",
            "type": "array",
            "items": {
                "type": "object",
                "required": ["place", "line", "count", "chars"],
                "properties": {
                    "place": { "type": "string" },
                    "line": { "type": "integer", "minimum": 0 },
                    "count": { "type": "integer", "minimum": 1 },
                    "chars": { "type": "array", "items": { "type": "string" } }
                }
            }
        }),
    );
    let required: Vec<&str> = props.keys().map(String::as_str).collect();
    json!({ "type": "object", "required": required, "properties": props })
}

/// `dots search` data: the source as resolved, and the matching bundles and packages.
fn search_data_schema() -> Value {
    let full = json!({
        "type": "object",
        "required": ["source", "commit", "sync", "query", "results", "counts"],
        "properties": {
            "source": {
                "type": "object",
                "required": ["input", "url", "kind", "ref", "alias"],
                "properties": {
                    "input": { "type": "string" },
                    "url": { "type": "string" },
                    "kind": { "enum": ["github", "ssh", "https", "local"] },
                    "ref": { "type": ["string", "null"] },
                    "alias": { "type": ["string", "null"] }
                }
            },
            "commit": { "type": "string", "pattern": "^[0-9a-f]{40}$" },
            "sync": { "enum": ["cloned", "fetched", "offline", "stale", "present"] },
            "query": { "type": ["string", "null"] },
            "results": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["kind", "name", "description", "address", "matched"],
                    "properties": {
                        "kind": { "enum": ["bundle", "package"] },
                        "name": { "type": "string" },
                        "description": { "type": ["string", "null"] },
                        "address": { "type": "string" },
                        "matched": { "enum": ["name", "description", null] }
                    }
                }
            },
            "counts": {
                "type": "object",
                "required": ["bundles", "packages"],
                "properties": {
                    "bundles": { "type": "integer", "minimum": 0 },
                    "packages": { "type": "integer", "minimum": 0 }
                }
            }
        }
    });
    // A failed search (bad source, unreachable, not offline-cached) reports an empty object.
    json!({ "anyOf": [{ "type": "object", "maxProperties": 0 }, full] })
}

/// The real-machine preview of `dots add` (`data.preview`): a verdict per package and per
/// file, the headline counts, and the packages that do not come to this machine. Read-only.
fn preview_schema() -> Value {
    let pkg = ["new", "adopt", "upgrade", "shadow", "conflict"];
    let file = ["new", "same", "replace", "edit", "blocked"];
    let counts = |words: &[&str]| {
        let props: serde_json::Map<String, Value> = words
            .iter()
            .map(|w| ((*w).to_string(), json!({ "type": "integer", "minimum": 0 })))
            .collect();
        json!({ "type": "object", "required": words, "properties": props })
    };
    json!({
        "type": "object",
        "description": "what adding would do on this machine; read-only, no code from the source runs",
        "required": ["packages", "files", "counts", "skipped", "read_only"],
        "properties": {
            "packages": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": [
                        "name", "provider", "native", "verdict", "have", "want", "managed",
                        "unchecked", "note", "shadow"
                    ],
                    "properties": {
                        "name": { "type": "string" },
                        "provider": { "type": ["string", "null"] },
                        "native": { "type": ["string", "null"] },
                        "verdict": { "enum": pkg },
                        "have": { "type": ["string", "null"] },
                        "want": { "type": ["string", "null"] },
                        "managed": { "type": "boolean", "description": "dots installed it earlier" },
                        "unchecked": { "type": "boolean", "description": "its state depends on code from the source, which a preview does not run" },
                        "note": { "type": "string" },
                        "shadow": {
                            "type": ["object", "null"],
                            "required": ["bin", "path", "owner", "wins"],
                            "properties": {
                                "bin": { "type": "string" },
                                "path": { "type": "string" },
                                "owner": { "type": ["string", "null"] },
                                "wins": { "enum": ["existing", "new", "unknown"] }
                            }
                        }
                    }
                }
            },
            "files": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "dst", "mode", "verdict", "note", "backup", "diff"],
                    "properties": {
                        "package": { "type": "string" },
                        "dst": { "type": "string" },
                        "mode": { "type": "string" },
                        "verdict": { "enum": file },
                        "note": { "type": "string" },
                        "backup": { "type": ["string", "null"] },
                        "diff": {
                            "type": ["object", "null"],
                            "required": ["kind", "lines"],
                            "properties": {
                                "kind": { "enum": ["structural", "text"] },
                                "lines": {
                                    "type": "array",
                                    "items": {
                                        "type": "object",
                                        "required": ["tag", "text"],
                                        "properties": {
                                            "tag": { "enum": ["+", "-", " ", "~"] },
                                            "text": { "type": "string" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            },
            "counts": {
                "type": "object",
                "required": ["packages", "files"],
                "properties": { "packages": counts(&pkg), "files": counts(&file) }
            },
            "skipped": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["name", "reason"],
                    "properties": {
                        "name": { "type": "string" },
                        "reason": { "type": "string" }
                    }
                }
            },
            "read_only": { "const": true }
        }
    })
}

/// `dots add` data: what was (or, with `--dry-run`, would be) added, and from where.
fn add_data_schema() -> Value {
    let full = json!({
        "type": "object",
        "required": [
            "mode", "kind", "name", "as", "source", "items", "counts", "dry_run", "applied",
            "files", "not_copied", "commit", "review", "preview"
        ],
        "properties": {
            "mode": { "enum": ["follow", "copy", "enable"] },
            "kind": { "enum": ["bundle", "package"] },
            "name": { "type": "string" },
            "as": { "type": ["string", "null"] },
            "source": {
                "type": "object",
                "required": ["input", "url", "kind", "ref", "alias", "rev"],
                "properties": {
                    "input": { "type": "string" },
                    "url": { "type": "string" },
                    "kind": { "enum": ["github", "ssh", "https", "local"] },
                    "ref": { "type": ["string", "null"] },
                    "alias": { "type": ["string", "null"] },
                    "rev": { "type": "string", "pattern": "^[0-9a-f]{40}$" }
                }
            },
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["kind", "name", "as", "description", "explicit", "scripts", "hooks"],
                    "properties": {
                        "kind": { "enum": ["bundle", "package"] },
                        "name": { "type": "string" },
                        "as": { "type": "string" },
                        "description": { "type": ["string", "null"] },
                        "explicit": { "type": "boolean" },
                        "scripts": { "type": "boolean" },
                        "hooks": { "type": "boolean" }
                    }
                }
            },
            "counts": {
                "type": "object",
                "required": ["bundles", "packages"],
                "properties": {
                    "bundles": { "type": "integer", "minimum": 0 },
                    "packages": { "type": "integer", "minimum": 0 }
                }
            },
            "dry_run": { "type": "boolean" },
            "applied": { "type": "boolean" },
            "files": { "type": "array", "items": { "type": "string" } },
            "not_copied": { "type": "array", "items": { "type": "string" } },
            "commit": { "type": ["string", "null"] },
            "review": review_schema(),
            "preview": preview_schema(),
            "skills": skills_schema()
        }
    });
    // A failed add (wrong kind, name collision, unreachable source) reports an empty object.
    json!({ "anyOf": [{ "type": "object", "maxProperties": 0 }, full] })
}

/// `dots sources` data: every `[[upstream]]` and every copy with an `[origin]`, how far behind
/// its source is, and what a pull would stop on.
fn sources_data_schema() -> Value {
    let nullable_str = json!({ "type": ["string", "null"] });
    let nullable_count = json!({ "type": ["integer", "null"], "minimum": 0 });
    let state = json!({ "enum": ["ok", "stale", "not-cached", "unreachable", "error"] });
    let source = json!({
        "type": "object",
        "required": [
            "name", "alias", "url", "follow", "rev", "head", "behind", "changed", "state",
            "detail", "checked_at", "imports", "trust", "scripts", "items", "pull_blockers"
        ],
        "properties": {
            "name": { "type": "string" },
            "alias": { "type": "string" },
            "url": { "type": "string" },
            "kind": { "enum": ["github", "ssh", "https", "local"] },
            "follow": nullable_str,
            "rev": nullable_str,
            "head": nullable_str,
            "behind": nullable_count,
            "changed": nullable_count,
            "state": state,
            "detail": nullable_str,
            "checked_at": nullable_str,
            "imports": { "type": "array", "items": { "type": "string" } },
            "trust": nullable_str,
            "scripts": nullable_str,
            "refreshed": { "type": "boolean" },
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["item", "kind", "name", "change"],
                    "properties": {
                        "item": { "type": "string" },
                        "kind": { "enum": ["bundle", "package"] },
                        "name": { "type": "string" },
                        "change": { "enum": ["same", "changed", "added", "removed"] }
                    }
                }
            },
            "pull_blockers": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["code", "message"],
                    "properties": {
                        "code": { "type": "string" },
                        "message": { "type": "string" }
                    }
                }
            }
        }
    });
    let copy = json!({
        "type": "object",
        "required": [
            "kind", "name", "key", "url", "path", "rev", "head", "behind", "moved",
            "removed_upstream", "state", "checked_at"
        ],
        "properties": {
            "kind": { "enum": ["bundle", "package"] },
            "name": { "type": "string" },
            "key": { "type": "string" },
            "url": { "type": "string" },
            "path": { "type": "string" },
            "rev": { "type": "string" },
            "head": nullable_str,
            "behind": nullable_count,
            "moved": { "type": ["boolean", "null"] },
            "removed_upstream": { "type": ["boolean", "null"] },
            "state": state,
            "checked_at": nullable_str
        }
    });
    json!({
        "type": "object",
        "properties": {
            "refreshed": { "type": "boolean" },
            "offline": { "type": "boolean" },
            "sources": { "type": "array", "items": source },
            "copies": { "type": "array", "items": copy }
        }
    })
}

/// `dots pull` data: per source (a followed upstream, or the copies from one repo) where it
/// moved from and to, what changed and what was decided; plus what was written.
fn pull_data_schema() -> Value {
    let nullable_str = json!({ "type": ["string", "null"] });
    let files = json!({ "type": "array", "items": { "type": "string" } });
    let source = json!({
        "type": "object",
        "required": [
            "name", "mode", "url", "from", "to", "behind", "status", "items", "blockers", "review"
        ],
        "properties": {
            "name": { "type": "string" },
            "mode": { "enum": ["follow", "copy"] },
            "url": { "type": "string" },
            "from": nullable_str,
            "to": nullable_str,
            "behind": { "type": ["integer", "null"], "minimum": 0 },
            "status": { "enum": [
                "up-to-date", "would-pull", "would-conflict", "pulled", "conflicts", "blocked",
                "unreachable", "not-cached", "error"
            ] },
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["kind", "name"],
                    "properties": {
                        "kind": { "enum": ["bundle", "package"] },
                        "name": { "type": "string" },
                        "change": { "enum": ["same", "changed", "added", "removed"] },
                        "from": { "type": "string" },
                        "to": { "type": "string" },
                        "status": { "type": "string" },
                        "files": {
                            "type": "object",
                            "properties": {
                                "updated": files, "merged": files, "conflicts": files,
                                "added": files, "removed": files
                            }
                        },
                        "review": review_schema()
                    }
                }
            },
            "blockers": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["code", "message"],
                    "properties": {
                        "code": { "type": "string" },
                        "message": { "type": "string" }
                    }
                }
            },
            "review": { "anyOf": [{ "type": "null" }, review_schema()] }
        }
    });
    json!({
        "type": "object",
        "properties": {
            "dry_run": { "type": "boolean" },
            "to": nullable_str,
            "sources": { "type": "array", "items": source },
            "skills": skills_schema(),
            "applied": { "type": "boolean" },
            "files": files,
            "commit": nullable_str
        }
    })
}

/// `dots eject` / `dots uneject` data: the item, the source it came from (or goes back to), what
/// was written and removed, and for `uneject` the override it needed or the edits it could not
/// express (a refusal carries `unexpressible` in `data`, with the error `uneject-not-expressible`).
fn eject_data_schema(uneject: bool) -> Value {
    let nullable_str = json!({ "type": ["string", "null"] });
    let strings = json!({ "type": "array", "items": { "type": "string" } });
    let mut properties = json!({
        "action": { "enum": [if uneject { "uneject" } else { "eject" }] },
        "dry_run": { "type": "boolean" },
        "applied": { "type": "boolean" },
        "item": {
            "type": "object",
            "required": ["kind", "key", "name", "address"],
            "properties": {
                "kind": { "enum": ["bundle", "package"] },
                "key": { "type": "string" },
                "name": { "type": "string" },
                "address": { "type": "string" }
            }
        },
        "source": {
            "type": "object",
            "required": ["alias", "url", "rev", "path", "tree"],
            "properties": {
                "alias": { "type": "string" },
                "url": { "type": "string" },
                "rev": { "type": "string" },
                "path": { "type": "string" },
                "tree": nullable_str,
                "new_entry": { "type": "boolean" }
            }
        },
        "files": strings,
        "removed": strings,
        "commit": nullable_str
    });
    let extra = if uneject {
        json!({
            "accepted_skills": {
                "description": "The followed skills the copy had, accepted again as they are: `[[skill]]` rows written with the lock.",
                "type": "array",
                "items": { "type": "string" }
            },
            "override": {
                "type": ["object", "null"],
                "properties": {
                    "file": { "type": "string" },
                    "keys": strings
                }
            },
            "unexpressible": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["file", "kind", "detail"],
                    "properties": {
                        "file": { "type": "string" },
                        "kind": { "enum": ["changed", "added", "removed", "mode", "setting"] },
                        "detail": { "type": "string" },
                        "diff": strings
                    }
                }
            }
        })
    } else {
        json!({
            "regenerated": { "type": "boolean" },
            "folded": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["file", "scope"],
                    "properties": {
                        "file": { "type": "string" },
                        "scope": { "type": "string" }
                    }
                }
            },
            "kept": { "description": "Overrides that still apply to the local item: machine and profile scopes, and per-file layers.", "type": "array", "items": { "type": "string" } }
        })
    };
    if let (Some(p), Some(e)) = (properties.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    json!({ "type": "object", "properties": properties })
}

/// `dots lint` data: what was checked and how many problems were found (the problems
/// themselves are `errors[]` and `warnings[]`).
fn lint_data_schema() -> Value {
    json!({
        "type": "object",
        "required": ["packages", "bundles", "errors", "warnings"],
        "properties": {
            "packages": { "type": "integer", "minimum": 0 },
            "bundles": { "type": "integer", "minimum": 0 },
            "errors": { "type": "integer", "minimum": 0 },
            "warnings": { "type": "integer", "minimum": 0 }
        }
    })
}

/// The `sudo` block of an `apply` or `upgrade` run.
fn sudo_data_schema() -> Value {
    json!({
        "type": "object",
        "description": "how sudo steps were handled: `skip` (plain apply), `with` (--with-sudo) or `only` (--sudo-only)",
        "required": ["mode", "skipped", "not_applied_ordinary"],
        "properties": {
            "mode": { "enum": ["skip", "with", "only"] },
            "skipped": {
                "type": "array",
                "description": "steps not applied because they need sudo (or depend on one that was not applied), with the reason",
                "items": {
                    "type": "object",
                    "required": ["name", "kind", "provider", "reason"],
                    "properties": {
                        "name": { "type": "string" },
                        "kind": { "enum": ["package", "setting"] },
                        "provider": { "type": "string" },
                        "reason": { "type": "string" }
                    }
                }
            },
            "not_applied_ordinary": { "type": "integer", "minimum": 0 }
        }
    })
}

/// The `sudo_auth` block of an `apply` or `upgrade` run: how root was obtained.
fn sudo_auth_data_schema() -> Value {
    json!({
        "type": ["object", "null"],
        "description": "how the run got root: null when it needed none (or, for `upgrade`, did not run `apply`)",
        "required": ["method", "authorized"],
        "properties": {
            "method": { "enum": ["cached", "terminal", "askpass", null], "description": "`cached` (a credential already existed), `terminal` (prompted on the terminal), `askpass` (password dialog); null when nothing was asked" },
            "authorized": { "type": "boolean", "description": "whether root steps could run" }
        }
    })
}

/// `dots upgrade` data: the `apply` run that moved the packages (when one ran), plus what moved
/// and what was left alone and why.
fn upgrade_data_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "sudo": sudo_data_schema(),
            "sudo_auth": sudo_auth_data_schema(),
            "upgrade": {
                "type": "object",
                "required": ["targets", "skipped"],
                "properties": {
                    "targets": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["package", "provider", "from", "to"],
                            "properties": {
                                "package": { "type": "string" },
                                "provider": { "type": "string" },
                                "from": { "type": "string" },
                                "to": { "type": ["string", "null"] }
                            }
                        }
                    },
                    "skipped": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["package", "reason"],
                            "properties": {
                                "package": { "type": "string" },
                                "reason": { "type": "string" }
                            }
                        }
                    },
                    "commit": { "type": ["string", "null"] }
                }
            }
        }
    })
}

/// `dots pin` / `dots unpin` data: the package file edited and the provider's native pin.
fn pin_data_schema() -> Value {
    json!({
        "type": "object",
        "required": ["package", "version", "file", "changed", "native", "commit"],
        "properties": {
            "package": { "type": "string" },
            "version": { "type": ["string", "null"] },
            "file": { "type": "string" },
            "changed": { "type": "boolean" },
            "native": {
                "type": ["object", "null"],
                "required": ["provider", "action", "commands"],
                "properties": {
                    "provider": { "type": "string" },
                    "action": { "enum": ["pin", "unpin"] },
                    "commands": { "type": "array", "items": { "type": "string" } }
                }
            },
            "commit": { "type": ["string", "null"] },
            // `min_rev` packages (and every `--from-build` run): one row per package. `to` is the
            // new `min_rev` (null when unchanged or removed), `kept_reason` why it was kept.
            "packages": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["name", "from", "to", "kept_reason"],
                    "properties": {
                        "name": { "type": "string" },
                        "from": { "type": "string" },
                        "to": { "type": ["string", "null"] },
                        "kept_reason": { "type": ["string", "null"] }
                    }
                }
            },
            "staged": { "type": "boolean" },
            // Why a `--from-build` run did nothing at all (`DOTS_NO_PIN`, a merge in progress).
            "skipped": { "type": ["string", "null"] }
        }
    })
}

fn root_ref_schema() -> Value {
    json!({
        "type": "object",
        "required": ["id", "name", "path", "branch"],
        "properties": {
            "id": { "type": ["string", "null"] },
            "name": { "type": "string" },
            "path": { "type": "string" },
            "branch": { "type": ["string", "null"] }
        }
    })
}

/// `dots use` and `dots try` data: the root left and entered, the file operations that
/// reconciled them, and what happened to the packages the old root installed. `try` adds
/// `trial`.
fn use_data_schema(trial: bool) -> Value {
    let mut v = json!({
        "type": "object",
        // A failed switch has an empty `data`.
        "properties": {
            "changed": { "type": "boolean" },
            "from": root_ref_schema(),
            "to": root_ref_schema(),
            "files": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "dst", "kind", "ok", "detail"],
                    "properties": {
                        "package": { "type": "string" },
                        "dst": { "type": "string" },
                        "kind": { "type": "string" },
                        "ok": { "type": "boolean" },
                        "detail": { "type": ["string", "null"] }
                    }
                }
            },
            "packages": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["name", "provider", "version", "choice", "result", "detail"],
                    "properties": {
                        "name": { "type": "string" },
                        "provider": { "type": "string" },
                        "version": { "type": ["string", "null"] },
                        "choice": { "enum": ["remove", "keep", "adopt"] },
                        "result": { "enum": ["removed", "kept", "adopted"] },
                        "detail": { "type": ["string", "null"] }
                    }
                }
            }
        }
    });
    if trial {
        v["properties"]["trial"] = json!({
            "type": "object",
            "required": ["name", "branch", "path", "from", "created"],
            "properties": {
                "name": { "type": "string" },
                "branch": { "type": ["string", "null"] },
                "path": { "type": "string" },
                "from": { "type": ["string", "null"] },
                "created": { "type": "boolean" },
                // The source the trial follows a package from (`--from <source>`), as in
                // `dots add`'s `source`; null for a trial branched from a ref.
                "source": { "type": ["object", "null"] }
            }
        });
        v["properties"]["skills"] = skills_schema();
    }
    v
}

/// `dots roots` data: the known roots and which one is active.
fn roots_data_schema() -> Value {
    json!({
        "type": "object",
        "required": ["active", "roots"],
        "properties": {
            "active": { "type": ["string", "null"] },
            "roots": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["id", "name", "path", "branch", "last_used", "active", "missing"],
                    "properties": {
                        "id": { "type": ["string", "null"] },
                        "name": { "type": "string" },
                        "path": { "type": "string" },
                        "branch": { "type": ["string", "null"] },
                        "last_used": { "type": ["string", "null"] },
                        "active": { "type": "boolean" },
                        "missing": { "type": "boolean" }
                    }
                }
            }
        }
    })
}

/// `dots diff` data: what differs between two roots' desired state.
fn diff_data_schema() -> Value {
    let change = json!({ "enum": ["added", "removed", "changed"] });
    json!({
        "type": "object",
        // A failed diff has an empty `data`.
        "properties": {
            "a": root_ref_schema(),
            "b": root_ref_schema(),
            "changed": { "type": "boolean" },
            "packages": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["name", "change"],
                    "properties": {
                        "name": { "type": "string" },
                        "change": change,
                        "fields": { "type": "array", "items": { "type": "string" } }
                    }
                }
            },
            "files": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "path", "change"],
                    "properties": {
                        "package": { "type": ["string", "null"] },
                        "path": { "type": "string" },
                        "change": change
                    }
                }
            },
            "settings": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "key", "change"],
                    "properties": {
                        "package": { "type": "string" },
                        "key": { "type": "string" },
                        "change": change,
                        "from": { "type": ["string", "null"] },
                        "to": { "type": ["string", "null"] }
                    }
                }
            }
        }
    })
}

/// `dots migrate` data: what moved, the provider commands that ran, and what was persisted.
fn migrate_data_schema() -> Value {
    json!({
        "type": "object",
        // A failed migration has an empty `data`, so nothing is required here.
        "properties": {
            "package": { "type": "string" },
            "from": { "type": "array", "items": { "type": "string" } },
            "to": { "type": "string" },
            "version": { "type": "string" },
            "installed": { "type": "boolean" },
            "removed": { "type": "array", "items": { "type": "string" } },
            "steps": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["provider", "action", "commands"],
                    "properties": {
                        "provider": { "type": "string" },
                        "action": { "enum": ["install", "remove"] },
                        "commands": { "type": "array", "items": { "type": "string" } }
                    }
                }
            },
            "file": { "type": "string" },
            "changed": { "type": "boolean" },
            "lock": { "type": "boolean" }
        }
    })
}

/// `dots watch --list` data: the poke links, their resolved sources and whether those exist.
fn watch_data_schema() -> Value {
    json!({
        "type": "object",
        "required": ["entries"],
        "properties": {
            "entries": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["dst", "src", "exists"],
                    "properties": {
                        "dst": { "type": "string" },
                        "src": { "type": "string" },
                        "exists": { "type": "boolean" }
                    }
                }
            }
        }
    })
}

/// `dots verify` data: every hash that was recomputed, and what it was compared with.
fn verify_data_schema() -> Value {
    let nullable_str = json!({ "type": ["string", "null"] });
    let count = json!({ "type": "integer", "minimum": 0 });
    json!({
        "type": "object",
        "required": ["item", "total", "verified", "mismatched", "changed", "missing",
                     "unverified", "checks"],
        "properties": {
            "item": nullable_str,
            "total": count,
            "verified": count,
            "mismatched": count,
            "changed": count,
            "missing": count,
            "unverified": count,
            "checks": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["kind", "item", "subject", "status", "expected", "actual",
                                 "source", "detail"],
                    "properties": {
                        "kind": { "enum": ["source", "file", "download", "upstream", "pin"] },
                        "item": { "type": "string" },
                        "subject": { "type": "string" },
                        "status": { "enum": ["ok", "mismatch", "changed", "missing", "unverified"] },
                        "expected": nullable_str,
                        "actual": nullable_str,
                        "source": { "type": "string" },
                        "detail": nullable_str
                    }
                }
            }
        }
    })
}

/// `dots lock --fix` data.
fn lock_data_schema() -> Value {
    json!({
        "type": "object",
        "required": ["path", "status", "fixed", "kept", "dropped", "had_markers"],
        "properties": {
            "path": { "type": "string" },
            "status": { "enum": ["missing", "valid", "pruned", "repaired"] },
            "fixed": { "type": "boolean" },
            "kept": { "type": "integer", "minimum": 0 },
            "dropped": { "type": "array", "items": { "type": "string" } },
            "had_markers": { "type": "boolean" },
            "duplicates": { "type": "integer", "minimum": 0 }
        }
    })
}

/// `dots plan` data (also the `plan` member of `apply`): package steps, the exact provider
/// commands grouped in batches, file steps, and counts.
fn plan_data_schema() -> Value {
    let nullable_str = json!({ "type": ["string", "null"] });
    // A provider switch: the old provider's copy that is removed (or kept) after the install.
    let replaces = json!({
        "type": "object",
        "required": ["provider", "name", "version", "removes", "keep", "commands"],
        "properties": {
            "provider": { "type": "string" },
            "name": { "type": "string" },
            "version": nullable_str,
            "removes": { "type": "boolean" },
            "keep": nullable_str,
            "commands": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["argv", "needs_root"],
                    "properties": {
                        "argv": { "type": "array", "items": { "type": "string" } },
                        "needs_root": { "type": "boolean" }
                    }
                }
            }
        }
    });
    json!({
        "type": "object",
        "required": ["empty", "steps", "batches", "files", "settings", "services", "shims", "hooks", "unplanned", "summary"],
        "properties": {
            "empty": { "type": "boolean" },
            "patched": patched_schema(),
            "held_skills": held_skills_schema(),
            "steps": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "provider", "name", "action", "from", "to",
                                 "needs_root", "interactive", "bootstrap", "batch", "after"],
                    "properties": {
                        "package": { "type": "string" },
                        "provider": { "type": "string" },
                        "name": { "type": "string" },
                        "action": { "enum": ["install", "upgrade", "downgrade"] },
                        "from": nullable_str,
                        "to": nullable_str,
                        "needs_root": { "type": "boolean" },
                        "sudo": { "type": ["string", "null"], "description": "why a plain `dots apply` skips this step (`requires_sudo`, `needs_root`, ...); null for an ordinary step" },
                        "interactive": { "type": "boolean" },
                        "bootstrap": { "type": "boolean" },
                        "note": nullable_str,
                        "replaces": replaces,
                        "batch": { "type": "integer", "minimum": 0 },
                        "after": { "type": "array", "items": { "type": "string" } }
                    }
                }
            },
            "batches": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["id", "provider", "packages", "interactive", "after", "commands"],
                    "properties": {
                        "id": { "type": "integer", "minimum": 0 },
                        "provider": { "type": "string" },
                        "packages": { "type": "array", "items": { "type": "string" } },
                        "interactive": { "type": "boolean" },
                        "sudo": { "type": "boolean" },
                        "after": { "type": "array", "items": { "type": "integer" } },
                        "commands": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["argv", "needs_root"],
                                "properties": {
                                    "argv": { "type": "array", "items": { "type": "string" } },
                                    "needs_root": { "type": "boolean" }
                                }
                            }
                        }
                    }
                }
            },
            "files": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "dst", "kind", "detail", "owned"],
                    "properties": {
                        "package": { "type": "string" },
                        "dst": { "type": "string" },
                        "kind": { "type": "string" },
                        "detail": { "type": "string" },
                        "owned": { "type": "boolean" }
                    }
                }
            },
            "settings": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "id", "label", "kind", "action", "detail", "root",
                                 "restart", "requires"],
                    "properties": {
                        "package": { "type": "string" },
                        "id": { "type": "string" },
                        "label": { "type": "string" },
                        "kind": { "enum": ["defaults", "registry", "xdg"] },
                        "action": { "enum": ["set", "restore", "delete"] },
                        "detail": { "type": "string" },
                        "root": { "type": "boolean" },
                        "restart": { "type": "array", "items": { "type": "string" } },
                        "requires": { "type": "array", "items": { "type": "string" } }
                    }
                }
            },
            "services": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "name", "manager", "action", "detail", "commands"],
                    "properties": {
                        "package": { "type": "string" },
                        "name": { "type": "string" },
                        "manager": { "enum": ["brew", "launchd", "systemd-user", "windows-startup"] },
                        "action": { "type": "string" },
                        "detail": { "type": "string" },
                        "commands": { "type": "array", "items": { "type": "string" } }
                    }
                }
            },
            "replaced": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "by", "reason", "provider", "name", "version",
                                 "removes", "keep", "commands"],
                    "properties": {
                        "package": { "type": "string" },
                        "by": { "type": "string" },
                        "reason": { "type": "string" },
                        "provider": { "type": "string" },
                        "name": { "type": "string" },
                        "version": nullable_str,
                        "removes": { "type": "boolean" },
                        "keep": nullable_str,
                        "commands": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["argv", "needs_root"],
                                "properties": {
                                    "argv": { "type": "array", "items": { "type": "string" } },
                                    "needs_root": { "type": "boolean" }
                                }
                            }
                        }
                    }
                }
            },
            "shims": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "name", "dst", "action", "target"],
                    "properties": {
                        "package": { "type": "string" },
                        "name": { "type": "string" },
                        "dst": { "type": "string" },
                        "action": { "enum": ["create", "update", "remove"] },
                        "target": nullable_str
                    }
                }
            },
            "hooks": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "event", "command", "why"],
                    "properties": {
                        "package": { "type": "string" },
                        "event": { "enum": ["pre_install", "post_install", "pre_files", "post_files"] },
                        "command": { "type": "string" },
                        "why": { "type": "string" }
                    }
                }
            },
            "unplanned": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "reason"],
                    "properties": {
                        "package": { "type": "string" },
                        "reason": { "type": "string" }
                    }
                }
            },
            "lock": {
                "type": "array",
                "description": "dots.lock rows that change or drift (present only when there are any)",
                "items": {
                    "type": "object",
                    "required": ["package", "provider", "platform", "from", "to", "rewrite", "drift"],
                    "properties": {
                        "package": { "type": "string" },
                        "provider": { "type": "string" },
                        "platform": { "type": "string" },
                        "from": nullable_str,
                        "to": nullable_str,
                        "rewrite": { "type": "boolean" },
                        "drift": nullable_str
                    }
                }
            },
            "summary": {
                "type": "object",
                "required": ["packages", "files", "settings", "services", "shims", "hooks", "downgrades", "root_actions"],
                "properties": {
                    "packages": { "type": "integer", "minimum": 0 },
                    "files": { "type": "integer", "minimum": 0 },
                    "settings": { "type": "integer", "minimum": 0 },
                    "services": { "type": "integer", "minimum": 0 },
                    "shims": { "type": "integer", "minimum": 0 },
                    "hooks": { "type": "integer", "minimum": 0 },
                    "downgrades": { "type": "integer", "minimum": 0 },
                    "root_actions": { "type": "integer", "minimum": 0 },
                    "sudo_steps": { "type": "integer", "minimum": 0 }
                }
            }
        }
    })
}

/// `dots apply` data: the plan that was (or, with `--dry-run`, would be) run, and what happened
/// to each package and file.
fn apply_data_schema() -> Value {
    let nullable_str = json!({ "type": ["string", "null"] });
    json!({
        "type": "object",
        "required": ["status", "run", "dry_run", "plan", "results", "files", "settings", "restarts",
                     "services", "shims", "hooks", "hooks_skipped", "todos", "sudo", "summary"],
        "properties": {
            "status": {
                "enum": ["done", "failed", "interrupted", "dry-run",
                         "confirmation-required", "declined", "plan-failed"]
            },
            "sudo": sudo_data_schema(),
            "sudo_auth": sudo_auth_data_schema(),
            "patched": patched_schema(),
            "held_skills": held_skills_schema(),
            "run": { "type": "string" },
            "dry_run": { "type": "boolean" },
            "plan": plan_data_schema(),
            "removals": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "provider", "name", "version", "removed", "detail"],
                    "properties": {
                        "package": { "type": "string" },
                        "provider": { "type": "string" },
                        "name": { "type": "string" },
                        "version": nullable_str,
                        "removed": { "type": "boolean" },
                        "detail": nullable_str,
                        "reason": { "type": "string" }
                    }
                }
            },
            "results": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "provider", "action", "from", "to", "status",
                                 "log", "error", "dur_ms"],
                    "properties": {
                        "package": { "type": "string" },
                        "provider": { "type": "string" },
                        "action": { "enum": ["install", "upgrade", "downgrade"] },
                        "from": nullable_str,
                        "to": nullable_str,
                        "status": { "enum": ["ok", "failed", "skipped-due-to-dep", "deferred", "not-run", "skipped-sudo", "not-selected"] },
                        "dependency": { "type": "string" },
                        "log": nullable_str,
                        "error": nullable_str,
                        "dur_ms": { "type": "integer", "minimum": 0 }
                    }
                }
            },
            "files": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "dst", "kind", "ok", "detail"],
                    "properties": {
                        "package": { "type": "string" },
                        "dst": { "type": "string" },
                        "kind": { "type": "string" },
                        "ok": { "type": "boolean" },
                        "detail": nullable_str
                    }
                }
            },
            "settings": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "id", "label", "action", "ok", "detail"],
                    "properties": {
                        "package": { "type": "string" },
                        "id": { "type": "string" },
                        "label": { "type": "string" },
                        "action": { "enum": ["set", "restore", "delete"] },
                        "ok": { "type": "boolean" },
                        "detail": nullable_str
                    }
                }
            },
            "restarts": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["app", "ok", "detail"],
                    "properties": {
                        "app": { "type": "string" },
                        "ok": { "type": "boolean" },
                        "detail": nullable_str
                    }
                }
            },
            "services": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "name", "manager", "action", "ok", "detail"],
                    "properties": {
                        "package": { "type": "string" },
                        "name": { "type": "string" },
                        "manager": { "type": "string" },
                        "action": { "type": "string" },
                        "ok": { "type": "boolean" },
                        "detail": nullable_str
                    }
                }
            },
            "shims": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "name", "dst", "action", "ok", "detail"],
                    "properties": {
                        "package": { "type": "string" },
                        "name": { "type": "string" },
                        "dst": { "type": "string" },
                        "action": { "enum": ["create", "update", "remove"] },
                        "ok": { "type": "boolean" },
                        "detail": nullable_str
                    }
                }
            },
            "hooks": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "event", "ok", "detail", "log"],
                    "properties": {
                        "package": { "type": "string" },
                        "event": { "enum": ["pre_install", "post_install", "pre_files", "post_files"] },
                        "ok": { "type": "boolean" },
                        "detail": nullable_str,
                        "log": nullable_str
                    }
                }
            },
            "hooks_skipped": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "event", "reason"],
                    "properties": {
                        "package": { "type": "string" },
                        "event": { "type": "string" },
                        "reason": { "type": "string" }
                    }
                }
            },
            "todos": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "reason"],
                    "properties": {
                        "package": { "type": "string" },
                        "reason": { "type": "string" }
                    }
                }
            },
            "summary": {
                "type": "object",
                "required": ["ok", "failed", "skipped", "deferred", "not_run", "files_ok", "files_failed",
                             "settings_ok", "settings_failed", "services_ok", "services_failed",
                             "shims_ok", "shims_failed", "hooks_ok", "hooks_failed"],
                "properties": {
                    "ok": { "type": "integer", "minimum": 0 },
                    "failed": { "type": "integer", "minimum": 0 },
                    "skipped": { "type": "integer", "minimum": 0 },
                    "skipped_sudo": { "type": "integer", "minimum": 0 },
                    "deferred": { "type": "integer", "minimum": 0 },
                    "not_run": { "type": "integer", "minimum": 0 },
                    "files_ok": { "type": "integer", "minimum": 0 },
                    "files_failed": { "type": "integer", "minimum": 0 },
                    "settings_ok": { "type": "integer", "minimum": 0 },
                    "settings_failed": { "type": "integer", "minimum": 0 },
                    "services_ok": { "type": "integer", "minimum": 0 },
                    "services_failed": { "type": "integer", "minimum": 0 },
                    "shims_ok": { "type": "integer", "minimum": 0 },
                    "shims_failed": { "type": "integer", "minimum": 0 },
                    "hooks_ok": { "type": "integer", "minimum": 0 },
                    "hooks_failed": { "type": "integer", "minimum": 0 }
                }
            }
        }
    })
}

pub fn schema_text(command: &str) -> String {
    let mut s = serde_json::to_string_pretty(&schema_for(command)).expect("schema serializes");
    s.push('\n');
    s
}

/// File name of the `--events` stream schema.
pub const EVENTS_SCHEMA_FILE: &str = "dots-events.schema.json";

pub fn events_schema_text() -> String {
    let mut s = serde_json::to_string_pretty(&events_schema()).expect("schema serializes");
    s.push('\n');
    s
}

/// JSON Schema of one line of the `--events` stream (`dots/events@1`): a `oneOf` over the event
/// objects, discriminated by `event`. Every event is open (`additionalProperties: true`) so
/// fields can be added within `@1`.
pub fn events_schema() -> Value {
    let int = json!({ "type": "integer", "minimum": 0 });
    let string = json!({ "type": "string" });
    let nullable_string = json!({ "type": ["string", "null"] });
    let boolean = json!({ "type": "boolean" });
    let strings = json!({ "type": "array", "items": { "type": "string" } });
    let diagnostic = json!({ "type": "object" });
    // One event: `event` const, `t_ms`, the required fields and the optional ones.
    let ev = |name: &str, required: &[&str], props: Vec<(&str, Value)>| -> Value {
        let mut properties = serde_json::Map::new();
        properties.insert("event".into(), json!({ "const": name }));
        properties.insert("t_ms".into(), int.clone());
        for (k, v) in props {
            properties.insert(k.into(), v);
        }
        let mut req: Vec<&str> = vec!["event", "t_ms"];
        req.extend(required);
        json!({
            "title": name,
            "type": "object",
            "required": req,
            "properties": properties,
            "additionalProperties": true
        })
    };
    let mut report_options: Vec<Value> = ["apply", "upgrade", "restore", "todo"]
        .iter()
        .map(|c| json!({ "$ref": schema_file_name(c) }))
        .collect();
    // Every other command (a usage error, or a failure before the command ran) answers with
    // the plain envelope.
    report_options.push(json!({
        "type": "object",
        "required": ["schema", "ok", "data", "warnings", "errors"],
        "properties": {
            "schema": { "type": "string", "pattern": "^dots/[a-z-]+@[0-9]+$" },
            "ok": { "type": "boolean" },
            "data": { "type": "object" },
            "warnings": { "type": "array", "items": diagnostic },
            "errors": { "type": "array", "items": diagnostic }
        }
    }));
    let events = vec![
        ev(
            "started",
            &["schema", "command", "run_id", "dots_version"],
            vec![
                ("schema", json!({ "const": "dots/events@1" })),
                ("command", string.clone()),
                ("run_id", nullable_string.clone()),
                ("dots_version", string.clone()),
            ],
        ),
        ev(
            "planned",
            &[
                "batches", "files", "settings", "services", "shims", "hooks", "sudo", "packages",
            ],
            vec![
                ("batches", int.clone()),
                ("files", int.clone()),
                ("settings", int.clone()),
                ("services", int.clone()),
                ("shims", int.clone()),
                ("hooks", int.clone()),
                ("sudo", int.clone()),
                ("packages", strings.clone()),
            ],
        ),
        ev(
            "batch-started",
            &[
                "step",
                "provider",
                "instance",
                "packages",
                "interactive",
                "sudo",
            ],
            vec![
                ("step", string.clone()),
                ("provider", string.clone()),
                ("instance", nullable_string.clone()),
                ("packages", strings.clone()),
                ("interactive", boolean.clone()),
                ("sudo", boolean.clone()),
            ],
        ),
        ev(
            "output",
            &["step", "line"],
            vec![
                ("step", string.clone()),
                ("line", string.clone()),
                ("truncated", boolean.clone()),
            ],
        ),
        ev(
            "batch-finished",
            &["step", "results"],
            vec![
                ("step", string.clone()),
                (
                    "results",
                    json!({
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["package", "action", "from", "to", "state", "dur_ms"],
                            "properties": {
                                "package": string.clone(),
                                "action": string.clone(),
                                "from": nullable_string.clone(),
                                "to": nullable_string.clone(),
                                "state": string.clone(),
                                "error": string.clone(),
                                "log": string.clone(),
                                "dur_ms": int.clone()
                            },
                            "additionalProperties": true
                        }
                    }),
                ),
            ],
        ),
        ev(
            "phase-started",
            &["phase", "total"],
            vec![
                (
                    "phase",
                    json!({ "enum": ["files", "settings", "services"] }),
                ),
                ("total", int.clone()),
            ],
        ),
        ev(
            "file-done",
            &["step", "package", "dst", "kind", "ok", "dur_ms"],
            vec![
                ("step", string.clone()),
                ("package", string.clone()),
                ("dst", string.clone()),
                ("kind", string.clone()),
                ("ok", boolean.clone()),
                ("detail", string.clone()),
                ("error", diagnostic.clone()),
                ("dur_ms", int.clone()),
            ],
        ),
        ev(
            "setting-done",
            &["package", "label", "ok", "dur_ms"],
            vec![
                ("package", string.clone()),
                ("label", string.clone()),
                ("ok", boolean.clone()),
                ("detail", string.clone()),
                ("dur_ms", int.clone()),
            ],
        ),
        ev(
            "service-done",
            &["package", "service", "action", "ok", "dur_ms"],
            vec![
                ("package", string.clone()),
                ("service", string.clone()),
                ("action", string.clone()),
                ("ok", boolean.clone()),
                ("detail", string.clone()),
                ("dur_ms", int.clone()),
            ],
        ),
        ev(
            "hook-started",
            &["step", "package", "hook"],
            vec![
                ("step", string.clone()),
                ("package", string.clone()),
                ("hook", string.clone()),
            ],
        ),
        ev(
            "hook-done",
            &["step", "package", "hook", "ok", "dur_ms"],
            vec![
                ("step", string.clone()),
                ("package", string.clone()),
                ("hook", string.clone()),
                ("ok", boolean.clone()),
                ("detail", string.clone()),
                ("log", string.clone()),
                ("dur_ms", int.clone()),
            ],
        ),
        ev(
            "shim-done",
            &["package", "bin", "action", "ok"],
            vec![
                ("package", string.clone()),
                ("bin", string.clone()),
                ("action", string.clone()),
                ("ok", boolean.clone()),
                ("detail", string.clone()),
            ],
        ),
        ev(
            "sudo",
            &["state"],
            vec![
                (
                    "state",
                    json!({ "enum": ["prompting", "authorized", "denied", "skipped"] }),
                ),
                (
                    "method",
                    json!({ "enum": ["cached", "terminal", "askpass", null] }),
                ),
                (
                    "reason",
                    json!({
                        "enum": ["declined", "no-prompt-available", "not-requested", "dependency-not-applied"],
                        "description": "why: `declined` (a `denied` event: the dialog was cancelled or the password refused; a `skipped` event follows), `no-prompt-available`, `not-requested` or `dependency-not-applied` (`--sudo-only` with root granted: an ordinary step the sudo step needs is missing) (a `skipped` event)"
                    }),
                ),
                (
                    "steps",
                    json!({
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["name", "what", "provider"],
                            "properties": {
                                "name": string.clone(),
                                "what": string.clone(),
                                "provider": string.clone()
                            },
                            "additionalProperties": true
                        }
                    }),
                ),
                ("hint", string.clone()),
            ],
        ),
        ev(
            "check-done",
            &["id", "result"],
            vec![
                ("id", string.clone()),
                (
                    "result",
                    json!({ "enum": ["closed", "reopened", "not-yet"] }),
                ),
            ],
        ),
        ev(
            "result",
            &["report", "exit"],
            vec![
                ("report", json!({ "anyOf": report_options })),
                ("exit", json!({ "type": "integer" })),
            ],
        ),
    ];
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": format!("https://dots.dev/schemas/{EVENTS_SCHEMA_FILE}"),
        "title": "dots --events (schema dots/events@1): one line of the stream",
        "oneOf": events
    })
}

fn state_words() -> Value {
    json!({ "enum": crate::State::ALL.iter().map(|s| s.word()).collect::<Vec<_>>() })
}

/// `checked_at`: the oldest fetch time of the cached installed and latest answers a report used.
fn checked_at_schema() -> Value {
    let ts = json!({ "type": ["string", "null"], "format": "date-time" });
    json!({
        "type": "object",
        "required": ["installed", "latest"],
        "properties": { "installed": ts, "latest": ts }
    })
}

/// `dots status` data: the summary and `--all` views (`items`, `counts`) or one package's deep
/// view (`view = "package"`).
fn status_data_schema() -> Value {
    let nullable_str = json!({ "type": ["string", "null"] });
    let item = json!({
        "type": "object",
        "required": ["area", "name", "package", "state", "provider", "want", "have", "latest",
                     "detail", "hints"],
        "properties": {
            "area": { "enum": ["packages", "files", "settings", "services", "todos", "git", "bins"] },
            "name": { "type": "string" },
            "package": { "type": "string" },
            "state": state_words(),
            "provider": nullable_str,
            "want": nullable_str,
            "have": nullable_str,
            "latest": nullable_str,
            "detail": { "type": "string" },
            "hints": { "type": "array", "items": { "type": "string" } },
            "patches": {
                "description": "On a file that `*.patch` layers change: the patches, lowest scope first (repo-relative paths where they are in the repo). Absent otherwise.",
                "type": "array",
                "items": { "type": "string" }
            },
            "held": {
                "description": "On a followed skill that is not placed (files area, mode `skill`): why, and the hash and command that accept it. Absent otherwise.",
                "type": "object",
                "required": ["item", "kind", "source", "package", "name", "reason", "sha256", "accept"],
                "properties": held_skill_schema()["properties"].clone()
            },
            "path": {
                "description": "On a package item whose package is defined in the repo: its repo-relative directory (`packages/cli/ripgrep`, categories included). Absent for unmanaged and orphan items and outside the packages area.",
                "type": "string"
            },
            "sudo": {
                "description": "Present when a plain `dots apply` skips the item because applying it needs sudo: why (`requires_sudo`, `needs_root`, `root`).",
                "type": "string"
            },
            "diff": {
                "description": "In the package deep view, on every file that is not ok: how the file on disk differs from what dots would write (`structural` lines are changed key paths, `text` lines are `-` on disk only, `+` dots would add, ` ` context). null when there is nothing to compare; absent outside the deep view.",
                "type": ["object", "null"],
                "required": ["kind", "lines"],
                "properties": {
                    "kind": { "enum": ["structural", "text"] },
                    "lines": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["tag", "text"],
                            "properties": {
                                "tag": { "enum": ["+", "-", " ", "~"] },
                                "text": { "type": "string" }
                            }
                        }
                    }
                }
            }
        }
    });
    let counts =
        json!({ "type": "object", "additionalProperties": { "type": "integer", "minimum": 1 } });
    let verdict = json!({
        "type": "object",
        "required": ["expr", "applies", "text"],
        "properties": {
            "expr": { "type": "string", "description": "The `when` as written." },
            "applies": { "type": "boolean", "description": "Its verdict on this machine." },
            "text": { "type": "string", "description": "The condition in plain language." },
            "from": { "type": "string", "description": "Where it is written: `package` or `bundle <name>`." }
        }
    });
    json!({
        "type": "object",
        "required": ["view", "header"],
        "properties": {
            "view": { "enum": ["summary", "all", "package"] },
            "checked_at": checked_at_schema(),
            "header": {
                "type": "object",
                "required": ["root", "branch", "commit", "dirty", "machine", "platform", "os",
                             "arch", "tags"],
                "properties": {
                    "root": { "type": "string" },
                    "branch": nullable_str,
                    "commit": nullable_str,
                    "dirty": { "type": "boolean" },
                    "machine": { "type": "string" },
                    "platform": { "type": "array", "items": { "type": "string" } },
                    "os": { "type": "string" },
                    "arch": { "type": "string" },
                    "tags": { "type": "array", "items": { "type": "string" } }
                }
            },
            "attention": { "type": "integer", "minimum": 0 },
            "counts": {
                "type": "object",
                "required": ["packages", "files", "settings", "services", "todos", "git", "bins"],
                "properties": {
                    "packages": counts, "files": counts, "settings": counts, "services": counts,
                    "todos": counts, "git": counts, "bins": counts
                }
            },
            "items": { "type": "array", "items": item },
            "unselected": {
                "description": "`--all` only: every package defined in the repo that no bundle used on this machine reaches (so it has no item), sorted by name. Not counted in `counts`.",
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["name", "path"],
                    "properties": {
                        "name": { "type": "string" },
                        "path": { "type": "string", "description": "The package's repo-relative directory." }
                    }
                }
            },
            "bundles": {
                "description": "`--all` only: every bundle of the repo.",
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["name", "description", "applies", "reason", "included_by",
                                 "includes", "packages"],
                    "properties": {
                        "name": { "type": "string" },
                        "path": {
                            "description": "The bundle's repo-relative file (`bundles/mac/mac-desktop.toml`, categories included).",
                            "type": "string"
                        },
                        "description": nullable_str,
                        "applies": { "type": "boolean" },
                        "reason": nullable_str,
                        "included_by": {
                            "description": "`machine` (the machine's own list) and the bundles that include it.",
                            "type": "array", "items": { "type": "string" }
                        },
                        "includes": { "type": "array", "items": { "type": "string" } },
                        "packages": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["name", "applies", "reason", "state"],
                                "properties": {
                                    "name": { "type": "string" },
                                    "applies": { "type": "boolean" },
                                    "reason": nullable_str,
                                    "state": state_words()
                                }
                            }
                        }
                    }
                }
            },
            "package": { "type": "string" },
            "description": nullable_str,
            "state": state_words(),
            "detail": nullable_str,
            "provider": { "type": ["object", "null"] },
            "versions": {
                "type": "object",
                "required": ["wanted", "installed", "locked", "latest"],
                "properties": {
                    "wanted": { "type": "string" },
                    "installed": nullable_str,
                    "locked": nullable_str,
                    "latest": nullable_str
                }
            },
            "inclusion": nullable_str,
            "depends_on": {
                "description": "The package's requirements with their constraint and current state.",
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["name", "constraint", "state"],
                    "properties": {
                        "name": { "type": "string" },
                        "constraint": nullable_str,
                        "state": state_words(),
                        "condition": verdict
                    }
                }
            },
            "needed_by": {
                "type": "object",
                "required": ["packages", "bundles"],
                "properties": {
                    "packages": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["name", "constraint"],
                            "properties": {
                                "name": { "type": "string" },
                                "constraint": nullable_str
                            }
                        }
                    },
                    "bundles": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["name"],
                            "properties": { "name": { "type": "string" } }
                        }
                    }
                }
            },
            "conditions": { "type": "array", "items": verdict },
            "files": { "type": "array", "items": item },
            "todos": { "type": "array", "items": item },
            "env": {
                "type": "object",
                "required": ["path", "vars", "source"],
                "properties": {
                    "path": { "type": "array", "items": { "type": "string" } },
                    "vars": { "type": "object", "additionalProperties": { "type": "string" } },
                    "source": { "type": "array", "items": { "type": "string" } }
                }
            },
            "overrides": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["scope", "file"],
                    "properties": {
                        "scope": { "enum": ["repo", "machine"] },
                        "file": { "type": "string" }
                    }
                }
            },
            "history": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["ts", "op"],
                    "properties": {
                        "ts": { "type": "string" },
                        "op": { "type": "string" },
                        "provider": nullable_str,
                        "from": nullable_str,
                        "to": nullable_str,
                        "exit": { "type": ["integer", "null"] },
                        "run": { "type": "string" }
                    }
                }
            }
        }
    })
}

/// `dots outdated` data: every checked package with its cached latest version.
fn outdated_data_schema() -> Value {
    let nullable_str = json!({ "type": ["string", "null"] });
    json!({
        "type": "object",
        "required": ["offline", "refreshed", "checked_at", "packages", "outdated", "unknown"],
        "properties": {
            "offline": { "type": "boolean" },
            "refreshed": { "type": "boolean" },
            "checked_at": checked_at_schema(),
            "outdated": { "type": "integer", "minimum": 0 },
            "unknown": { "type": "array", "items": { "type": "string" } },
            "packages": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["package", "provider", "wanted", "installed", "latest", "state"],
                    "properties": {
                        "package": { "type": "string" },
                        "provider": { "type": "string" },
                        "wanted": { "type": "string" },
                        "installed": { "type": "string" },
                        "latest": nullable_str,
                        "state": { "enum": ["ok", "outdated", null] }
                    }
                }
            }
        }
    })
}

fn bin_entry_schema() -> Value {
    let nullable_str = json!({ "type": ["string", "null"] });
    json!({
        "type": "object",
        "required": ["bin", "path", "real_path", "package", "native", "provider", "version",
                     "class", "wins", "shadowed", "shim", "notes", "hint"],
        "properties": {
            "bin": { "type": "string" },
            "path": { "type": "string" },
            "real_path": { "type": "string" },
            "package": nullable_str,
            "native": nullable_str,
            "provider": nullable_str,
            "version": nullable_str,
            "class": { "enum": ["managed", "orphan", "unmanaged", "unknown"] },
            "dependency": { "type": "boolean" },
            "superseded_by": nullable_str,
            "wins": { "type": "boolean" },
            "shadowed": { "type": "boolean" },
            "shim": nullable_str,
            "notes": { "type": "array", "items": { "type": "string" } },
            "hint": nullable_str
        }
    })
}

/// `dots bins` data: every executable on PATH with its owner.
fn bins_data_schema() -> Value {
    json!({
        "type": "object",
        "required": ["target", "bins", "summary"],
        "properties": {
            "target": { "type": ["string", "null"] },
            "bins": { "type": "array", "items": bin_entry_schema() },
            "summary": {
                "type": "object",
                "required": ["total", "managed", "unmanaged", "unknown", "shadowed"],
                "properties": {
                    "total": { "type": "integer", "minimum": 0 },
                    "managed": { "type": "integer", "minimum": 0 },
                    "unmanaged": { "type": "integer", "minimum": 0 },
                    "unknown": { "type": "integer", "minimum": 0 },
                    "shadowed": { "type": "integer", "minimum": 0 }
                }
            }
        }
    })
}

/// `dots log` data: the merged timeline, newest first. Journal rows carry `run`, `exit`, `host`;
/// commit rows carry `commit`, `subject`, `author` and the dots trailers.
fn log_data_schema() -> Value {
    let s_null = || json!({ "type": ["string", "null"] });
    json!({
        "type": "object",
        "required": ["package", "since", "host", "entries", "runs"],
        "properties": {
            "package": { "type": ["string", "null"] },
            "since": { "type": ["string", "null"] },
            "host": { "type": ["string", "null"] },
            "runs": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["run", "ts", "command", "changes", "failures", "machine", "rev"],
                    "properties": {
                        "run": { "type": "string" },
                        "ts": { "type": "string" },
                        "command": s_null(),
                        "changes": { "type": "integer", "minimum": 0 },
                        "failures": { "type": "integer", "minimum": 0 },
                        "machine": { "type": "string" },
                        "rev": s_null()
                    }
                }
            },
            "entries": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["kind", "ts", "op", "pkg", "provider", "from", "to", "root",
                                 "rev", "machine", "run", "exit", "commit", "subject", "author"],
                    "properties": {
                        "kind": { "enum": ["journal", "commit"] },
                        "ts": { "type": "string" },
                        "op": { "type": "string" },
                        "pkg": s_null(),
                        "provider": s_null(),
                        "from": s_null(),
                        "to": s_null(),
                        "root": s_null(),
                        "rev": s_null(),
                        "machine": { "type": "string" },
                        "run": s_null(),
                        "exit": { "type": ["integer", "null"] },
                        "commit": s_null(),
                        "subject": s_null(),
                        "author": s_null(),
                        "trailers": {
                            "type": "object",
                            "properties": {
                                "op": s_null(),
                                "packages": { "type": "array", "items": { "type": "string" } },
                                "origin": s_null()
                            }
                        }
                    }
                }
            }
        }
    })
}

/// `dots which` data: every copy of one executable, in PATH order.
fn which_data_schema() -> Value {
    json!({
        "type": "object",
        "required": ["bin", "copies"],
        "properties": {
            "bin": { "type": "string" },
            "copies": { "type": "array", "items": bin_entry_schema() }
        }
    })
}

/// `dots config` data: the action plus its result. A secret setting always has `value: null`
/// and `redacted: true`; its real value never appears.
fn config_data_schema() -> Value {
    let scope = json!({ "enum": ["default", "bundle", "upstream", "repo", "profile", "machine"] });
    let nullable_scope = json!({ "type": ["string", "null"], "enum": ["default", "bundle", "upstream", "repo", "profile", "machine", null] });
    let setting = json!({
        "type": "object",
        "required": ["id", "package", "key", "type", "value", "scope", "default", "required",
                     "ask", "secret", "redacted", "applies", "missing"],
        "properties": {
            "id": { "type": "string" },
            "package": { "type": "string" },
            "key": { "type": "string" },
            "type": { "enum": ["bool", "int", "float", "string", "enum", "list<string>", "path"] },
            "description": { "type": ["string", "null"] },
            "value": {},
            "scope": nullable_scope,
            "default": {},
            "required": { "type": "boolean" },
            "ask": { "type": "boolean" },
            "secret": { "type": "boolean" },
            "redacted": { "type": "boolean" },
            "values": { "type": "array", "items": { "type": "string" } },
            "applies": { "type": "boolean" },
            "missing": { "type": "boolean" },
            "active": { "type": "boolean" }
        },
        "if": { "properties": { "secret": { "const": true } }, "required": ["secret"] },
        "then": { "properties": { "value": { "type": "null" }, "default": { "type": "null" } } }
    });
    let layer = json!({
        "type": "object",
        "required": ["scope", "set", "value", "source", "winner"],
        "properties": {
            "scope": scope,
            "set": { "type": "boolean" },
            "value": {},
            "source": { "type": ["string", "null"] },
            "line": { "type": ["integer", "null"] },
            "winner": { "type": "boolean" },
            "valid": { "type": ["boolean", "null"] },
            "error": { "type": ["string", "null"] }
        }
    });
    json!({
        "type": "object",
        "properties": {
            "action": { "enum": ["list", "get", "set", "unset", "explain"] },
            "settings": { "type": "array", "items": setting },
            "id": { "type": "string" },
            "scope": { "type": ["string", "null"] },
            "value": {},
            "redacted": { "type": "boolean" },
            "secret": { "type": "boolean" },
            "winner": nullable_scope,
            "scopes": { "type": "array", "items": layer },
            "removed": { "type": "boolean" },
            "committed": { "type": "boolean" },
            "file": { "type": "string" },
            "effective_value": {},
            "effective_scope": nullable_scope
        },
        "allOf": [
            { "if": { "properties": { "action": { "const": "list" } }, "required": ["action"] },
              "then": { "required": ["settings"] } },
            { "if": { "properties": { "action": { "const": "explain" } }, "required": ["action"] },
              "then": { "required": ["id", "scopes", "winner", "value", "redacted", "secret"] } },
            { "if": { "properties": { "action": { "const": "get" } }, "required": ["action"] },
              "then": { "required": ["id", "value", "scope", "redacted", "secret"] } },
            { "if": { "properties": { "action": { "const": "set" } }, "required": ["action"] },
              "then": { "required": ["id", "scope", "file", "value", "redacted", "committed"] } },
            { "if": { "properties": { "action": { "const": "unset" } }, "required": ["action"] },
              "then": { "required": ["id", "scope", "removed"] } },
            { "if": { "properties": { "redacted": { "const": true } }, "required": ["redacted"] },
              "then": { "properties": { "value": { "type": "null" } } } }
        ]
    })
}

/// `dots questions` data: every unanswered question with its recommended answer.
fn questions_data_schema() -> Value {
    json!({
        "type": "object",
        "required": ["questions", "unanswered", "required_unanswered"],
        "properties": {
            "unanswered": { "type": "integer", "minimum": 0 },
            "required_unanswered": { "type": "integer", "minimum": 0 },
            "questions": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["id", "kind", "name", "question", "required", "recommended", "answer"],
                    "properties": {
                        "id": { "type": "string", "pattern": "^(setting|bundle|tag):" },
                        "kind": { "enum": ["setting", "bundle", "tag"] },
                        "name": { "type": "string" },
                        "question": { "type": "string" },
                        "description": { "type": ["string", "null"] },
                        "required": { "type": "boolean" },
                        "recommended": {},
                        "answer": { "type": "string" },
                        "package": { "type": "string" },
                        "key": { "type": "string" },
                        "type": { "type": "string" },
                        "values": { "type": "array", "items": { "type": "string" } },
                        "secret": { "type": "boolean" },
                        "reason": { "enum": ["ask", "required"] }
                    },
                    "allOf": [
                        { "if": { "properties": { "kind": { "const": "setting" } }, "required": ["kind"] },
                          "then": { "required": ["package", "key", "type", "secret", "reason"] } },
                        { "if": { "properties": { "kind": { "enum": ["bundle", "tag"] } }, "required": ["kind"] },
                          "then": { "properties": { "recommended": { "const": true } } } },
                        { "if": { "properties": { "secret": { "const": true } }, "required": ["secret"] },
                          "then": { "properties": { "recommended": { "type": "null" } } } }
                    ]
                }
            }
        }
    })
}

/// `dots doctor` data: one entry per check, each with its findings.
fn doctor_data_schema() -> Value {
    json!({
        "type": "object",
        "required": ["checks", "summary"],
        "properties": {
            "checks": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["id", "status", "findings"],
                    "properties": {
                        "id": { "type": "string" },
                        "status": { "enum": ["ok", "warn", "error"] },
                        "findings": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["subject", "severity", "message", "fix"],
                                "properties": {
                                    "subject": { "type": "string" },
                                    "severity": { "enum": ["warn", "error"] },
                                    "message": { "type": "string" },
                                    "fix": { "type": "string" }
                                }
                            }
                        }
                    }
                }
            },
            "summary": {
                "type": "object",
                "required": ["errors", "warnings", "passed"],
                "properties": {
                    "errors": { "type": "integer", "minimum": 0 },
                    "warnings": { "type": "integer", "minimum": 0 },
                    "passed": { "type": "integer", "minimum": 0 }
                }
            }
        }
    })
}

fn show_data_schema() -> Value {
    let origin = json!({
        "type": "object",
        "required": ["path", "scope", "source"],
        "properties": {
            "path": { "type": "string" },
            "scope": { "enum": ["definition", "repo", "profile", "machine"] },
            "source": { "type": "string" },
            "file": { "type": ["string", "null"] },
            "line": { "type": ["integer", "null"] }
        }
    });
    json!({
        "type": "object",
        "required": ["address", "effective", "value", "text"],
        "properties": {
            "address": { "type": "string" },
            "effective": { "type": "boolean" },
            "value": {},
            "text": { "type": "array", "items": { "type": "string" } },
            "provenance": { "type": "array", "items": origin },
            "overrides": { "type": "array", "items": { "type": "string" } }
        }
    })
}

/// `dots edit` data: a read (`target` .. `sha`) or a write (`written` .. `diagnostics`, no
/// `content`). Terminal mode reports `path`, `created` and `valid`. On `edit-conflict` the
/// envelope is a failure whose `data` holds `current_sha`.
fn edit_data_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "target": { "type": "string" },
            "kind": { "enum": ["package", "file", "bundle", "override", "todo", "machine"] },
            "path": { "type": "string" },
            "exists": { "type": "boolean" },
            "read_only": { "type": "boolean" },
            "language": { "enum": ["toml", "markdown", "json", "yaml", "text"] },
            "content": { "type": "string" },
            "sha": { "type": ["string", "null"], "pattern": "^[0-9a-f]{64}$" },
            "current_sha": { "type": ["string", "null"], "pattern": "^[0-9a-f]{64}$" },
            "written": { "type": "boolean" },
            "created": { "type": "boolean" },
            "valid": { "type": "boolean" },
            "diagnostics": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["severity", "code", "message", "line", "col"],
                    "properties": {
                        "severity": { "enum": ["error", "warning"] },
                        "code": { "type": "string" },
                        "message": { "type": "string" },
                        "line": { "type": ["integer", "null"] },
                        "col": { "type": ["integer", "null"] }
                    }
                }
            }
        }
    })
}

fn override_data_schema() -> Value {
    let scope = json!({ "enum": ["repo", "profile", "machine"] });
    json!({
        "type": "object",
        "required": ["action"],
        "properties": {
            "action": { "enum": ["list", "edit", "diff"] },
            "scopes": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["scope", "location", "overrides"],
                    "properties": {
                        "scope": scope,
                        "location": { "type": "string" },
                        "overrides": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["target", "file", "keys"],
                                "properties": {
                                    "target": { "type": "string" },
                                    "file": { "type": "string" },
                                    "keys": { "type": "array", "items": { "type": "string" } }
                                }
                            }
                        }
                    }
                }
            },
            "address": { "type": "string" },
            "scope": scope,
            "path": { "type": "string" },
            "created": { "type": "boolean" },
            "changes": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["path", "change"],
                    "properties": {
                        "path": { "type": "string" },
                        "change": { "enum": ["added", "removed", "changed"] },
                        "before": {},
                        "after": {},
                        "source": { "type": ["string", "null"] }
                    }
                }
            }
        }
    })
}
