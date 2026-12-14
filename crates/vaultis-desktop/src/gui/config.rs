//! The Config screen: category lists, view defaults, appearance, volume size,
//! redundancy, backups and the export directory.

use super::*;

impl GuiApp {
    pub(super) fn ui_config(&mut self, ui: &mut egui::Ui) {
        let accent = accent(self.theme);
        // Back sits FIRST, at the left edge where a back control is looked for, and
        // the heading follows it — the old order put the way out after the title.
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("⬅ Back").clicked() {
                self.compact.armed = false;
                self.screen = Screen::Main;
            }
            ui.add_space(4.0);
            section_heading(ui, "Configuration", accent);
        });
        ui.add_space(4.0);
        ui.separator();
        // Show where this vault lives on disk (the vault.pmv path; its parent dir holds
        // the manifest/ and volume/ too).
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Vault location").weak().small());
            ui.label(egui::RichText::new(self.path.display().to_string()).monospace().small());
        });
        // Read from the decrypted (authenticated) vault — never the plaintext marker file or
        // the file's mtime, which anyone with write access to the folder can set.
        let updated = self.vault_ref().vault.last_updated_at;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Last updated").weak().small());
            let text = if updated > 0 { format_time(updated) } else { "not recorded yet".to_string() };
            ui.label(egui::RichText::new(text).monospace().small());
        });
        if !self.writable {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(
                    "🔒  Read-only: no vault field can be edited. The color theme and the view \
                     defaults below can still be changed (they are local preferences); \
                     backup and document export are still available.",
                )
                .color(egui::Color32::from_rgb(170, 90, 0)),
            );
        }

        // These `bool` flags are the deferred-action pattern: rendering only
        // *sets* them; the actual vault mutations happen after the closures below
        // return, so we never hold a render-time borrow of `self` and a write
        // borrow at the same time.
        let mut add_asset = false;
        let mut add_account = false;
        let mut add_subtype = false;
        let mut do_backup = false;
        let mut do_safety_all = false;
        let mut set_export = false;
        let mut set_volume = false;
        let mut set_redundancy = false;
        let mut start_merge = false;
        let mut sync_types = false;
        let mut compact_preview = false;
        let mut compact_arm = false;
        let mut compact_go = false;
        let mut compact_cancel = false;
        // Deferred DELETE actions: which category the user clicked × on (handled after
        // the render closures, same borrow-discipline as the add_* flags).
        let mut remove_asset: Option<String> = None;
        let mut remove_account: Option<String> = None;
        let mut remove_subtype: Option<(String, String)> = None;
        // Snapshot the category lists + volume cap (from the open vault) before the
        // render closure borrows `self` mutably for the text inputs.
        let cur_volume_mib = self.vault_ref().volume_max_size() / (1024 * 1024);
        // The current on-disk depth, to skip a no-op Apply. The picker's selection
        // lives in the PERSISTENT `self.cfg_redundancy` (seeded when Config opened),
        // not a frame-local, so it survives until the user clicks Apply.
        let cur_redundancy = self.vault_ref().redundancy();
        let cats = self.vault_ref().categories();
        let type_names = cats.account_type_names();
        // Owned snapshots so the render closures don't hold a borrow of `self`/`cats`.
        let asset_names: Vec<String> = cats.asset.clone();
        // Each account type with its subtypes kept as a list (so each gets its own ×).
        let account_list: Vec<(String, Vec<String>)> =
            cats.account.iter().map(|t| (t.name.clone(), t.subtypes.clone())).collect();

        egui::ScrollArea::both().auto_shrink([false, false]).id_salt("config_scroll").show(ui, |ui| {
            // Appearance: a color-theme picker. Changing it applies live and is
            // saved to a small preferences file (it carries no vault data), so it
            // works in read-only mode too and persists to the next launch.
            config_heading(ui, "Appearance");
            egui::ComboBox::from_label("Color theme").selected_text(self.theme.label()).show_ui(ui, |ui| {
                for t in Theme::ALL {
                    ui.selectable_value(&mut self.theme, t, t.label());
                }
            });
            // Interface scale: the second styling axis. Applied and saved by `render`
            // the moment the selection changes, so the effect is immediate and survives
            // the next launch — like the theme, it is a preference in <vault_root>/prefs.json
            // and holds no vault data, so it works in read-only mode too.
            egui::ComboBox::from_label("Interface size")
                .selected_text(self.ui_scale.label())
                .show_ui(ui, |ui| {
                    for sc in UiScale::ALL {
                        ui.selectable_value(&mut self.ui_scale, sc, sc.label());
                    }
                });
            ui.label(
                egui::RichText::new(
                    "Scales the whole window — text, buttons and spacing together. \
                     Useful if the default is hard to read.",
                )
                .small()
                .weak(),
            );
            egui::ComboBox::from_label("Typeface")
                .selected_text(self.font.label())
                .show_ui(ui, |ui| {
                    for f in FontChoice::ALL {
                        ui.selectable_value(&mut self.font, f, f.label());
                    }
                });
            ui.label(
                egui::RichText::new(
                    "Both typefaces are built into the program — nothing is loaded from \
                     this computer, so it looks the same everywhere.",
                )
                .small()
                .weak(),
            );
            ui.add_space(14.0);

            // View defaults: cosmetic UI preferences (`<vault_root>/prefs.json`), not vault
            // content — so they work in read-only mode too and persist to the next launch.
            // Each checkbox binds to the saved-default field, saves on change, and applies to
            // the live view state so the effect is immediate; the saved value re-seeds these
            // on the next vault open (see `GuiApp::new` and the tab-switch reset).
            //
            // "Reveal all passwords by default" deliberately is NOT here. prefs.json sits
            // unencrypted beside the vault folders, so anyone who can write to the media
            // without knowing the passwords authors it — and a persisted reveal-all would let
            // that tampering unmask every password on open. Reveal stays a per-session toggle
            // that always starts off (see the prefs comment in `prefs.rs`).
            config_heading(ui, "View defaults");
            if ui
                .checkbox(&mut self.group_assets_default, "Group assets by default")
                .changed()
            {
                crate::save_group_assets_default(&self.vault_root, self.group_assets_default);
                self.asset_grouped = self.group_assets_default;
            }
            if ui
                .checkbox(&mut self.group_accounts_default, "Group accounts by default")
                .changed()
            {
                crate::save_group_accounts_default(&self.vault_root, self.group_accounts_default);
                self.acct_grouped = self.group_accounts_default;
            }
            ui.add_space(14.0);

            config_heading(ui, "Asset / Liability types");
            // One chip per type with a delete (×) button. The × only deletes when the
            // type is unused by a live record (else a status message explains why).
            ui.horizontal_wrapped(|ui| {
                for name in &asset_names {
                    ui.label(egui::RichText::new(name).weak());
                    // The category list is stored independently of records; tag entries no
                    // live record uses so the user can see what's safe to delete.
                    if self.vault_ref().asset_type_usage(name) == 0 {
                        ui.label(egui::RichText::new("· unused").weak().italics());
                    }
                    if self.writable
                        && ui.small_button("×").on_hover_text(format!("Delete “{name}” (only if unused)")).clicked()
                    {
                        remove_asset = Some(name.clone());
                    }
                    ui.add_space(8.0);
                }
            });
            ui.horizontal(|ui| {
                ui.add_enabled(
                    self.writable,
                    egui::TextEdit::singleline(&mut self.new_asset_type).hint_text("New type").desired_width(fit(ui, 240.0)),
                );
                if self.writable && ui.button("Add type").clicked() {
                    add_asset = true;
                }
            });

            ui.add_space(14.0);
            config_heading(ui, "Account types & subtypes");
            // Each type on its own row: a × to delete the type (blocked while it has
            // subtypes or is in use), then each subtype with its own × (blocked if used).
            for (name, subs) in &account_list {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(name).strong());
                    if self.vault_ref().account_type_usage(name) == 0 {
                        ui.label(egui::RichText::new("· unused").weak().italics());
                    }
                    if self.writable
                        && ui
                            .small_button("×")
                            .on_hover_text("Delete type (only if it has no subtypes and is unused)")
                            .clicked()
                    {
                        remove_account = Some(name.clone());
                    }
                    ui.label(":");
                    if subs.is_empty() {
                        ui.label(egui::RichText::new("—").weak());
                    }
                    for sub in subs {
                        ui.label(egui::RichText::new(sub).weak());
                        if self.vault_ref().account_subtype_usage(name, sub) == 0 {
                            ui.label(egui::RichText::new("· unused").weak().italics());
                        }
                        if self.writable
                            && ui.small_button("×").on_hover_text(format!("Delete subtype “{sub}” (only if unused)")).clicked()
                        {
                            remove_subtype = Some((name.clone(), sub.clone()));
                        }
                        ui.add_space(6.0);
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.add_enabled(
                    self.writable,
                    egui::TextEdit::singleline(&mut self.new_account_type)
                        .hint_text("New account type")
                        .desired_width(fit(ui, 220.0)),
                );
                if self.writable && ui.button("Add type").clicked() {
                    add_account = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label("Add subtype to:");
                // Pick the type the subtype belongs to.
                let cur = if self.new_subtype_for.is_empty() { "(choose type)".to_string() } else { self.new_subtype_for.clone() };
                ui.add_enabled_ui(self.writable, |ui| {
                    egui::ComboBox::from_id_salt("subtype_for").selected_text(cur).show_ui(ui, |ui| {
                        for name in &type_names {
                            ui.selectable_value(&mut self.new_subtype_for, name.clone(), name);
                        }
                    });
                });
                ui.add_enabled(
                    self.writable,
                    egui::TextEdit::singleline(&mut self.new_subtype_name).hint_text("New subtype").desired_width(fit(ui, 180.0)),
                );
                if self.writable && ui.button("Add subtype").clicked() {
                    add_subtype = true;
                }
            });

            ui.add_space(16.0);
            ui.separator();
            config_heading(ui, "Export directory");
            ui.label(
                egui::RichText::new(
                    "Where the per-document Export buttons write the decrypted file. Each export \
                     is saved under this directory, recreating the document's folder structure from \
                     inside the vault — you are never asked for a path at export time. Stored as a \
                     local preference (not in the vault), so it can be set even in read-only mode.",
                )
                .weak(),
            );
            ui.horizontal(|ui| {
                ui.label("Export directory:");
                // Deliberately NOT gated on `writable`: the export dir is a local preference,
                // so a read-only session (e.g. an heir) can set where to extract documents.
                ui.add(egui::TextEdit::singleline(&mut self.export_dir).hint_text("/path/to/exports").desired_width(fit(ui, 340.0)));
                if ui.button("Set").clicked() {
                    set_export = true;
                }
            });

            ui.add_space(16.0);
            ui.separator();
            config_heading(ui, "Backup");
            ui.label(
                egui::RichText::new(
                    "Copies the encrypted vault and its document archive into a directory, \
                     timestamped to the second. Nothing is decrypted.",
                )
                .weak(),
            );
            ui.horizontal(|ui| {
                ui.label("Destination directory:");
                ui.add(egui::TextEdit::singleline(&mut self.backup_dest).hint_text("/path/to/backups").desired_width(fit(ui, 340.0)));
                if ui.button("Backup now").clicked() {
                    do_backup = true;
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .button("Safety-copy all vaults now")
                    .on_hover_text(
                        "Copy every vault under the vault root, encrypted as it is, into a \
                         vaultis-backups folder beside them.",
                    )
                    .clicked()
                {
                    do_safety_all = true;
                }
            });
            ui.label(
                egui::RichText::new(format!(
                    "Safety copies go to vaultis-backups beside your vault folders: the same place a new \
                     version copies a vault to before it first changes it. The newest \
                     {} of each kind are kept per vault. They are on the same disk as the vaults — \
                     use Backup above for a copy that survives the drive.",
                    vault::KEEP_SAFETY_COPIES
                ))
                .weak(),
            );

            if self.writable {
                ui.add_space(16.0);
                ui.separator();
                config_heading(ui, "Storage — volume size");
                ui.label(
                    egui::RichText::new(format!(
                        "New documents roll into a fresh volume once a partition passes this size. \
                         Current: {cur_volume_mib} MiB. Changing it affects only future placement."
                    ))
                    .weak(),
                );
                ui.horizontal(|ui| {
                    ui.label("New size (MiB):");
                    ui.add(egui::TextEdit::singleline(&mut self.cfg_volume_size).hint_text("e.g. 256").desired_width(fit(ui, 140.0)));
                    if ui.button("Set volume size").clicked() {
                        set_volume = true;
                    }
                });

                ui.add_space(16.0);
                ui.separator();
                config_heading(ui, "Compact the vault");
                ui.label(
                    egui::RichText::new(
                        "Frees space for good. A replaced or deleted document leaves its old \
                         encrypted blocks in the archive, where anyone with both passwords and a \
                         copy of the files could still recover it; removing them ends that. Each \
                         record's edit history keeps every earlier value, old passwords included; \
                         trimming it removes them from the vault. The vault's own audit log is \
                         always kept. An interruption leaves either the old vault or the \
                         compacted one.",
                    )
                    .weak(),
                );
                ui.checkbox(&mut self.compact.volume, "Remove leftover document blocks");
                ui.checkbox(&mut self.compact.history, "Trim edit history");
                if self.compact.history {
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        ui.radio_value(&mut self.compact.history_all, true, "All of it");
                        ui.radio_value(&mut self.compact.history_all, false, "Older than");
                        ui.add_enabled(
                            !self.compact.history_all,
                            egui::TextEdit::singleline(&mut self.compact.before)
                                .hint_text("YYYY-MM-DD")
                                .desired_width(fit(ui, 120.0)),
                        );
                    });
                }
                ui.checkbox(&mut self.compact.backup_first, "Back up first, to the Backup destination above");
                ui.horizontal(|ui| {
                    if ui.button("Preview").clicked() {
                        compact_preview = true;
                    }
                    if ui.button("Compact now…").clicked() {
                        compact_arm = true;
                    }
                });
                if self.compact.armed {
                    let backup = if self.compact.backup_first {
                        "A backup of the encrypted vault is made first."
                    } else {
                        "No backup will be made."
                    };
                    ui.colored_label(
                        egui::Color32::from_rgb(0xC0, 0x30, 0x30),
                        format!("Compacting cannot be undone. {backup}"),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Compact").clicked() {
                            compact_go = true;
                        }
                        if ui.button("Cancel").clicked() {
                            compact_cancel = true;
                        }
                    });
                }

                ui.add_space(16.0);
                ui.separator();
                config_heading(ui, "Vault file redundancy (advanced)");
                ui.label(
                    egui::RichText::new(
                        "Keeps extra encrypted copies of the small vault file so a damaged \
                         vault.pmv can be recovered in place: a same-generation mirror plus N \
                         prior generations (also an 'undo last save'). 0 = off. This does NOT \
                         replace off-device backups, and it leaves more old encrypted data on disk.",
                    )
                    .weak(),
                );
                ui.horizontal(|ui| {
                    ui.label("Copies to keep:");
                    egui::ComboBox::from_id_salt("redundancy")
                        .selected_text(if self.cfg_redundancy == 0 { "Off".to_string() } else { self.cfg_redundancy.to_string() })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.cfg_redundancy, 0, "Off");
                            for n in 1..=5u32 {
                                ui.selectable_value(&mut self.cfg_redundancy, n, n.to_string());
                            }
                        });
                    if ui.button("Apply").clicked() {
                        set_redundancy = true;
                    }
                });

                ui.add_space(16.0);
                ui.separator();
                config_heading(ui, "Update from another vault");
                ui.label(
                    egui::RichText::new(
                        "Pull records that are newer (or new) in ANOTHER vault — together with the \
                         documents they reference — into this one. One-way and additive: it never \
                         deletes anything here. You'll choose the other vault's folder and enter its \
                         two passwords, then preview the exact changes before applying.",
                    )
                    .weak(),
                );
                if ui.button("Update from another vault…").clicked() {
                    start_merge = true;
                }

                ui.add_space(16.0);
                ui.separator();
                config_heading(ui, "Sync types from records");
                ui.label(
                    egui::RichText::new(
                        "Scan every record and add any asset/account type or subtype it uses that \
                         is missing from the lists above — useful after pulling in records (from a \
                         merge or import) whose types aren't yet listed here.",
                    )
                    .weak(),
                );
                if ui.button("Sync types from records").clicked() {
                    sync_types = true;
                }
            }
        });

        // Deferred actions (kept out of the closures to keep borrows simple).
        if add_asset {
            let name = self.new_asset_type.trim().to_string();
            // `Ok(true)` = added, `Ok(false)` = no-op (duplicate/empty), `Err` = save failure.
            match self.vault.as_mut().expect("vault open on config").add_asset_type(&name) {
                Ok(true) => {
                    self.status = format!("Added asset/liability type “{name}”.");
                    self.new_asset_type.clear();
                }
                Ok(false) => self.refuse("Type is empty or already exists."),
                Err(e) => self.fail(format!("Save failed: {e}")),
            }
        }
        if add_account {
            let name = self.new_account_type.trim().to_string();
            match self.vault.as_mut().expect("vault open on config").add_account_type(&name) {
                Ok(true) => {
                    self.status = format!("Added account type “{name}”.");
                    self.new_account_type.clear();
                }
                Ok(false) => self.refuse("Type is empty or already exists."),
                Err(e) => self.fail(format!("Save failed: {e}")),
            }
        }
        if add_subtype {
            let ty = self.new_subtype_for.clone();
            let sub = self.new_subtype_name.trim().to_string();
            if ty.is_empty() {
                self.refuse("Choose an account type for the subtype.");
            } else {
                match self
                    .vault
                    .as_mut()
                    .expect("vault open on config")
                    .add_account_subtype(&ty, &sub)
                {
                    Ok(true) => {
                        self.status = format!("Added subtype “{sub}” under “{ty}”.");
                        self.new_subtype_name.clear();
                    }
                    Ok(false) => self.refuse("Subtype is empty or already exists."),
                    Err(e) => self.fail(format!("Save failed: {e}")),
                }
            }
        }
        // Deferred DELETE handlers. A refusal (in use / has subtypes) is a normal
        // status message, not a failure; only a real save error reads as "failed".
        if let Some(name) = remove_asset {
            // A save failure must surface in the conspicuous banner (via `fail`), not just the
            // weak status line — a refusal (in use / not found) is an ordinary status message.
            match self.vault.as_mut().expect("vault open on config").remove_asset_type(&name) {
                Ok(CategoryRemoval::Removed) => self.status = format!("Deleted asset/liability type “{name}”."),
                Ok(CategoryRemoval::InUse(n)) => self.refuse(format!("Can’t delete “{name}”: still used by {n} record(s).")),
                Ok(CategoryRemoval::NotFound) => self.refuse(format!("“{name}” was not found.")),
                Ok(CategoryRemoval::HasSubtypes) => unreachable!("asset types have no subtypes"),
                Err(e) => self.fail(format!("Delete failed: {e}")),
            }
        }
        if let Some(name) = remove_account {
            match self.vault.as_mut().expect("vault open on config").remove_account_type(&name) {
                Ok(CategoryRemoval::Removed) => self.status = format!("Deleted account type “{name}”."),
                Ok(CategoryRemoval::HasSubtypes) => self.refuse(format!("Can’t delete “{name}”: delete its subtypes first.")),
                Ok(CategoryRemoval::InUse(n)) => self.refuse(format!("Can’t delete “{name}”: still used by {n} account(s).")),
                Ok(CategoryRemoval::NotFound) => self.refuse(format!("“{name}” was not found.")),
                Err(e) => self.fail(format!("Delete failed: {e}")),
            }
        }
        if let Some((ty, sub)) = remove_subtype {
            match self.vault.as_mut().expect("vault open on config").remove_account_subtype(&ty, &sub) {
                Ok(CategoryRemoval::Removed) => self.status = format!("Deleted subtype “{sub}” under “{ty}”."),
                Ok(CategoryRemoval::InUse(n)) => self.refuse(format!("Can’t delete “{sub}”: still used by {n} account(s).")),
                Ok(CategoryRemoval::NotFound) => self.refuse(format!("“{sub}” was not found under “{ty}”.")),
                Ok(CategoryRemoval::HasSubtypes) => unreachable!("a subtype has no subtypes"),
                Err(e) => self.fail(format!("Delete failed: {e}")),
            }
        }
        if set_export {
            // Held for THIS SESSION only, never written to disk. It names where cleartext
            // exports land — the CSV carries every password in the clear — and the only file
            // this app writes is `<vault_root>/prefs.json`, which anyone with write access to
            // the vault media (but not the passwords) can edit. Persisting it there would let
            // tampering redirect those secrets; see the prefs comment in `prefs.rs`. Normalize
            // the value: trimmed, with a pasted "Copy as path" quote pair stripped.
            let dir = records::unquote_path(&self.export_dir).to_string();
            self.export_dir = dir.clone();
            // Tell the user NOW if the folder they just picked is one every Export button
            // will refuse, instead of letting them discover it at the first export.
            match crate::checked_export_dir(&self.path, &dir) {
                _ if dir.is_empty() => self.status = "Export directory cleared.".into(),
                Ok(_) => self.status = format!("Export directory set to {dir} (this session only)."),
                Err(msg) => self.refuse(msg),
            }
        }
        if do_backup {
            let dest = records::unquote_path(&self.backup_dest).to_string();
            if dest.is_empty() {
                self.refuse("Enter a backup destination directory.");
            } else if let Some(ov) = self.vault.as_ref() {
                // Use the OPEN handle's backup (reuses this session's write lock).
                // Calling the free `vault::backup` here would self-deadlock: it tries
                // to re-acquire the per-fd flock this session already holds → Locked.
                match ov.backup(Path::new(&dest)) {
                    Ok(p) => self.status = format!("Backed up to {}", p.display()),
                    Err(e) => self.fail(format!("Backup failed: {e}")),
                }
            }
        }
        if do_safety_all {
            self.safety_copy_all_vaults();
        }
        if set_volume {
            match self.cfg_volume_size.trim().parse::<u64>() {
                Ok(mib) if mib >= 1 => {
                    let bytes = mib.saturating_mul(1024 * 1024);
                    match self.vault.as_mut().expect("vault open on config").set_volume_max_size(bytes) {
                        Ok(()) => {
                            self.status = format!("Volume size set to {mib} MiB (applies to future documents).");
                            self.cfg_volume_size.clear();
                        }
                        Err(e) => self.fail(format!("Save failed: {e}")),
                    }
                }
                // Any other case: a parse error, or 0.
                _ => self.refuse("Enter a whole number of MiB (at least 1)."),
            }
        }
        if set_redundancy && self.cfg_redundancy != cur_redundancy {
            let choice = self.cfg_redundancy;
            match self.vault.as_mut().expect("vault open on config").set_redundancy(choice) {
                Ok(()) => {
                    self.status = if choice == 0 {
                        "Vault file redundancy turned off (extra copies removed).".into()
                    } else {
                        format!("Vault file redundancy set to {choice} (mirror + {choice} prior generation(s)).")
                    };
                }
                Err(e) => self.fail(format!("Save failed: {e}")),
            }
        }
        if start_merge {
            // Enter the merge flow with fresh state. Pre-fill the source folder with the
            // vault root (the folder that holds vaults) as a convenient starting point.
            self.reset_merge();
            self.merge_src_dir = records::unquote_path(&self.vault_root).to_string();
            self.screen = Screen::Merge;
        }
        if sync_types {
            match self.vault.as_mut().expect("vault open on config").sync_types_from_records() {
                Ok(0) => self.status = "Types already in sync — nothing to add.".into(),
                Ok(n) => self.status = format!("Added {n} type(s) from records to the lists."),
                Err(e) => self.fail(format!("Sync failed: {e}")),
            }
        }
        if compact_cancel {
            self.compact.armed = false;
        }
        if compact_preview || compact_arm || compact_go {
            match self.compact_options() {
                Err(msg) => {
                    self.compact.armed = false;
                    self.refuse(msg);
                }
                Ok(opts) if compact_preview => {
                    let report = self.vault_ref().compact_dry_run(&opts);
                    self.status = compact_summary(&report, &opts, true);
                }
                Ok(_) if compact_arm => self.compact.armed = true,
                Ok(opts) => {
                    self.compact.armed = false;
                    self.run_compaction(opts);
                }
            }
        }

        if !self.status.is_empty() {
            ui.separator();
            let text = egui::RichText::new(&self.status);
            let text = if self.status_is_alert() {
                text.color(alert_color(ui.visuals())).strong()
            } else {
                text.weak()
            };
            ui.label(text);
        }
    }
}

/// The "Compact the vault" form. Removing leftover document blocks is on by default:
/// it changes nothing a user can see. Trimming history is opt-in, since it removes the
/// edit trail.
pub(super) struct CompactForm {
    pub(super) volume: bool,
    pub(super) history: bool,
    /// Trim all history, or only entries older than `before` (a UTC date).
    pub(super) history_all: bool,
    pub(super) before: String,
    pub(super) backup_first: bool,
    /// "Compact now…" was clicked and the confirmation row is showing.
    pub(super) armed: bool,
}

impl Default for CompactForm {
    fn default() -> Self {
        CompactForm {
            volume: true,
            history: false,
            history_all: true,
            before: String::new(),
            backup_first: true,
            armed: false,
        }
    }
}

/// The tabs whose forms hold an edit buffer, with the names the tab bar shows.
const EDIT_TABS: [(Tab, &str); 9] = [
    (Tab::Urgent, "Urgent"),
    (Tab::Instructions, "Instructions"),
    (Tab::TrustWill, "Trust and Will"),
    (Tab::Assets, "Assets and Liabilities"),
    (Tab::Accounts, "Accounts"),
    (Tab::RealEstate, "Real Estate"),
    (Tab::Taxes, "Taxes"),
    (Tab::GeneralDocuments, "General Documents"),
    (Tab::Zakat, "Zakat"),
];

impl GuiApp {
    /// The compaction form's choices as core options, or why they cannot run.
    pub(super) fn compact_options(&self) -> Result<vault::CompactOptions, String> {
        let f = &self.compact;
        if !f.volume && !f.history {
            return Err("Choose what to compact: leftover document blocks, edit history, or both.".into());
        }
        let history_cutoff = if f.history && !f.history_all {
            Some(records::parse_ymd_utc(f.before.trim()).ok_or("Enter the history cutoff as a date, YYYY-MM-DD.")?)
        } else {
            None
        };
        Ok(vault::CompactOptions {
            volume: f.volume,
            json: f.history,
            history_cutoff,
            drop_all_history: f.history && f.history_all,
        })
    }

    /// Compact the open vault. Refused while any form holds unsaved edits: the rewrite
    /// changes every record's history underneath the forms, and Zakat's Save writes its
    /// whole table back. Skipped when there is nothing to reclaim. Backs up first unless
    /// the user opted out, through this session's own handle, which already holds the
    /// write lock.
    pub(super) fn run_compaction(&mut self, opts: vault::CompactOptions) {
        if let Some((_, name)) = EDIT_TABS.into_iter().find(|(tab, _)| self.has_unsaved_edits_in(*tab)) {
            self.refuse(format!("Save or discard the open edit on the {name} tab before compacting."));
            return;
        }
        let pre = self.vault_ref().compact_dry_run(&opts);
        if pre.bytes_reclaimed == 0 && pre.history_removed == 0 {
            self.status = "Nothing to compact: no leftover document blocks and no history to trim.".into();
            return;
        }
        let mut backup = None;
        if self.compact.backup_first {
            let dest = records::unquote_path(&self.backup_dest).to_string();
            if dest.is_empty() {
                self.refuse("Enter a backup destination under Backup, or untick “Back up first”.");
                return;
            }
            let vault_dir = self.path.parent().unwrap_or(Path::new("."));
            if crate::dest_inside(vault_dir, Path::new(&dest)) {
                self.refuse("The backup destination must be outside the vault folder.");
                return;
            }
            match self.vault_ref().backup(Path::new(&dest)) {
                Ok(p) => backup = Some(p),
                Err(e) => {
                    self.fail(format!("Backup failed, so nothing was compacted: {e}"));
                    return;
                }
            }
        }
        match self.vault.as_mut().expect("vault open on config").compact(&opts) {
            Ok(report) => {
                let mut msg = compact_summary(&report, &opts, false);
                if let Some(p) = &backup {
                    msg.push_str(&format!(" Backup: {}", p.display()));
                }
                self.status = msg;
                // No form held unsaved edits, so re-reading every buffer loses nothing and
                // brings each one's history in line with the trimmed vault.
                for (tab, _) in EDIT_TABS {
                    self.sync_edit_buffer(tab);
                }
            }
            Err(e) => {
                // As after an interrupted password change or update: the handle may be
                // poisoned, or hold a history trim that never reached the disk. Drop it,
                // releasing the lock, and unlock again, which finishes or discards any
                // staged rewrite.
                self.vault = None;
                self.auth_mode = AuthMode::Unlock;
                self.screen = Screen::Auth;
                self.wipe_passwords();
                self.auth_error = Some(format!("Compacting was interrupted: {e}. Unlock again to recover."));
            }
        }
    }
}

/// One status line for a compaction preview (`dry`) or result.
fn compact_summary(r: &vault::CompactReport, opts: &vault::CompactOptions, dry: bool) -> String {
    let mut parts = Vec::new();
    if opts.volume {
        parts.push(if dry {
            format!("would free {} of leftover document data", size_text(r.bytes_reclaimed))
        } else {
            format!(
                "freed {} of leftover document data ({} → {} partitions)",
                size_text(r.bytes_reclaimed),
                r.partitions_before,
                r.partitions_after
            )
        });
    }
    if opts.json {
        let verb = if dry { "would remove" } else { "removed" };
        parts.push(format!("{verb} {} history entries", r.history_removed));
    }
    let lead = if dry { "Compacting" } else { "Compacted:" };
    format!("{lead} {}.", parts.join(" and "))
}

/// A byte count as people read it: 0 bytes, 900 bytes, 12.3 KiB, 4.0 MiB, 1.2 GiB.
pub(super) fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 3] = ["KiB", "MiB", "GiB"];
    if bytes < 1024 {
        return format!("{bytes} bytes");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// A Config-screen section heading: accent-colored, with the vertical rhythm that
/// separates one settings group from the next. Config used to run every group
/// together in one undifferentiated column.
fn config_heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(egui::RichText::new(text).strong().size(16.0).color(ui_accent(ui)));
    ui.add_space(4.0);
}

impl GuiApp {
    /// "Safety-copy all vaults now": a `manual` safety copy (see `vault/upgrade.rs`) of every
    /// vault under the vault root, plus the open one wherever it lives. The open vault goes
    /// through its own handle, which already holds the single-writer lock a fresh copy would
    /// otherwise try to take; a vault another session is writing reports as busy.
    pub(super) fn safety_copy_all_vaults(&mut self) {
        let scan = crate::launch::discover_vaults(&self.vault_root);
        let mut targets: Vec<std::path::PathBuf> = scan
            .vaults
            .iter()
            .map(|name| crate::launch::vault_file(&crate::launch::join_root_name(&self.vault_root, name)))
            .collect();
        if self.vault.is_some() && !targets.iter().any(|t| same_vault_path(t, &self.path)) {
            targets.push(self.path.clone());
        }
        if targets.is_empty() {
            self.refuse("No vaults found under the vault root to copy.");
            return;
        }
        let mut saved: Vec<std::path::PathBuf> = Vec::new();
        let mut failed: Vec<String> = Vec::new();
        for target in &targets {
            let result = match self.vault.as_ref() {
                Some(ov) if same_vault_path(target, &self.path) => ov.manual_safety_copy(),
                _ => vault::manual_safety_copy(target),
            };
            let name = target.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            match result {
                Ok(copy) => saved.push(copy),
                Err(VaultError::Locked) => failed.push(format!("{name} (open for editing elsewhere)")),
                Err(e) => failed.push(format!("{name} ({e})")),
            }
        }
        // Where the copies went: `<parent>/vaultis-backups`, one folder per distinct parent.
        let mut folders: Vec<String> = saved
            .iter()
            .filter_map(|p| p.parent()?.parent().map(|f| f.display().to_string()))
            .collect();
        folders.sort();
        folders.dedup();
        if failed.is_empty() {
            self.status = format!(
                "Saved safety copies of {} vault(s) to {} (same disk — not a substitute for Backup).",
                saved.len(),
                folders.join(", ")
            );
        } else {
            self.fail(format!(
                "Saved safety copies of {} of {} vault(s); could not copy: {}",
                saved.len(),
                targets.len(),
                failed.join("; ")
            ));
        }
    }
}
