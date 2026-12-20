//! The Clipboard page: history of text and pictures with search, filters, pin, edit, copy
//! again, send to phones, open links and delete.

use std::collections::HashMap;

use eframe::egui::{self, Align, Layout, RichText, Vec2};

use crate::cliphist::{Entry, History};
use crate::receiver::HubCmd;
use crate::theme::{DANGER, accent, muted, on_accent};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Text,
    Links,
    Pictures,
    Pinned,
}

#[derive(Default)]
pub struct ClipPage {
    search: String,
    filter: Filter,
    editing: Option<(u64, String)>,
    /// Picture textures by file name.
    tex: HashMap<String, egui::TextureHandle>,
}

fn ago(at: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(at);
    let s = now.saturating_sub(at);
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86_399 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86_400),
    }
}

impl ClipPage {
    pub fn show(&mut self, ui: &mut egui::Ui, clips: &History, sync_on: bool, mut send: impl FnMut(HubCmd), mut enable_sync: impl FnMut()) {
        let all = clips.list();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Clipboard").font(crate::text::semibold(26.0)));
                ui.label(RichText::new(format!("{} items · {} pinned", all.len(), all.iter().filter(|e| e.pinned).count())).color(muted()));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(all.iter().any(|e| !e.pinned), egui::Button::new(RichText::new("Clear unpinned").color(DANGER))).clicked() {
                    clips.clear_unpinned();
                }
            });
        });
        ui.add_space(10.0);
        if !sync_on {
            crate::theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label("Clipboard sync is off, so nothing new is recorded.");
                    if ui.add(egui::Button::new(RichText::new("Turn on").color(on_accent())).fill(accent())).clicked() {
                        enable_sync();
                    }
                });
            });
            ui.add_space(8.0);
        }
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search").desired_width(260.0));
            for (f, label) in
                [(Filter::All, "All"), (Filter::Text, "Text"), (Filter::Links, "Links"), (Filter::Pictures, "Pictures"), (Filter::Pinned, "Pinned")]
            {
                if ui.selectable_label(self.filter == f, label).clicked() {
                    self.filter = f;
                }
            }
        });
        ui.add_space(8.0);
        let q = self.search.to_lowercase();
        let shown: Vec<&Entry> = all
            .iter()
            .filter(|e| q.is_empty() || e.text.to_lowercase().contains(&q))
            .filter(|e| match self.filter {
                Filter::All => true,
                Filter::Text => e.image.is_none() && e.link().is_none(),
                Filter::Links => e.link().is_some(),
                Filter::Pictures => e.image.is_some(),
                Filter::Pinned => e.pinned,
            })
            .collect();
        if shown.is_empty() {
            ui.add_space(20.0);
            ui.label(
                RichText::new(if all.is_empty() { "Nothing yet. Text and pictures copied here or on a phone show up here." } else { "Nothing matches." })
                    .color(muted()),
            );
            return;
        }
        for e in shown {
            self.card(ui, clips, e, &mut send);
            ui.add_space(6.0);
        }
    }

    fn card(&mut self, ui: &mut egui::Ui, clips: &History, e: &Entry, send: &mut impl FnMut(HubCmd)) {
        let stroke = if e.pinned { egui::Stroke::new(1.5, accent()) } else { egui::Stroke::NONE };
        crate::theme::card().stroke(stroke).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(path) = e.image_path() {
                let name = e.image.clone().unwrap_or_default();
                if !self.tex.contains_key(&name)
                    && let Some((w, h, px)) = std::fs::read(&path).ok().and_then(|b| crate::clipboard::decode_png(&b))
                {
                    let t = ui.ctx().load_texture(format!("clip-{name}"), egui::ColorImage::from_rgba_unmultiplied([w, h], &px), egui::TextureOptions::LINEAR);
                    self.tex.insert(name.clone(), t);
                }
                if let Some(t) = self.tex.get(&name) {
                    let sz = t.resolution_vec2();
                    let k = (200.0 / sz.y).min(ui.available_width() / sz.x).min(1.0);
                    ui.add(egui::Image::new(t).fit_to_exact_size(sz * k).corner_radius(8.0));
                }
            } else if let Some((id, draft)) = self.editing.as_mut().filter(|(id, _)| *id == e.id) {
                let id = *id;
                ui.add(egui::TextEdit::multiline(draft).desired_rows(4).desired_width(f32::INFINITY));
                let draft = draft.clone();
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("Save and copy").color(on_accent())).fill(accent())).clicked() {
                        clips.set_text(id, draft.clone());
                        send(HubCmd::ClipboardSet(draft));
                        self.editing = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.editing = None;
                    }
                });
            } else {
                if let Some(link) = e.link() {
                    ui.hyperlink_to(RichText::new(&link).color(accent()), &link);
                    if e.text.trim() != link {
                        ui.label(RichText::new(e.text.chars().take(400).collect::<String>()).color(muted()));
                    }
                } else {
                    let t: String = e.text.chars().take(600).collect();
                    ui.add(egui::Label::new(t).wrap());
                }
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let who = if e.from_phone { "Phone" } else { "PC" };
                ui.label(RichText::new(format!("{}{who} · {}", if e.pinned { "📌 " } else { "" }, ago(e.at))).small().color(muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(RichText::new("Delete").color(DANGER)).clicked() {
                        clips.remove(e.id);
                    }
                    if ui.button(if e.pinned { "Unpin" } else { "Pin" }).clicked() {
                        clips.toggle_pin(e.id);
                    }
                    if let Some(path) = e.image_path() {
                        if ui.button("Save…").on_hover_text("Saves the picture in Downloads").clicked() {
                            let inbox = crate::transfer::inbox_dir();
                            let dir = inbox.parent().unwrap_or(&inbox);
                            let dest = hb_core::files::free_path(dir, "Clipboard picture.png");
                            let _ = std::fs::copy(&path, dest);
                        }
                        if ui.button("To phones").clicked()
                            && let Ok(b) = std::fs::read(&path)
                        {
                            send(HubCmd::ClipboardImageOut(b));
                        }
                        if ui.add(egui::Button::new(RichText::new("Copy").color(on_accent())).fill(accent())).clicked()
                            && let Ok(b) = std::fs::read(&path)
                        {
                            send(HubCmd::ClipboardSetPng(b));
                        }
                    } else {
                        if ui.button("Edit").clicked() {
                            self.editing = Some((e.id, e.text.clone()));
                        }
                        if let Some(link) = e.link()
                            && ui.button("Open").clicked()
                        {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(link));
                        }
                        if ui.button("To phones").clicked() {
                            send(HubCmd::ClipboardOut(e.text.clone()));
                        }
                        if ui.add(egui::Button::new(RichText::new("Copy").color(on_accent())).fill(accent())).clicked() {
                            send(HubCmd::ClipboardSet(e.text.clone()));
                        }
                    }
                });
            });
        });
        let _ = Vec2::ZERO;
    }
}
