//! Transfer queue panel: active jobs, history, failures and the activity log.

use std::collections::BTreeMap;
use std::time::Instant;

use chrono::{DateTime, Local};
use egui::{Align, Color32, Layout, RichText, ScrollArea, Sense, Ui, vec2};
use egui_phosphor::regular as icons;
use rust_i18n::t;
use transfera_core::transfer::{Direction, JobId, JobInfo, TransferEvent};

use crate::format;
use crate::theme::{self, Palette};

#[derive(Debug, Clone, PartialEq)]
pub enum JobState {
    Queued,
    Running,
    /// Waiting before attempt `attempt` of `max` after a failure.
    Retrying {
        attempt: u32,
        max: u32,
        at: Instant,
        error: String,
    },
    Done,
    Skipped(String),
    Failed(String),
    Cancelled,
}

impl JobState {
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            JobState::Queued | JobState::Running | JobState::Retrying { .. }
        )
    }
}

pub struct Job {
    pub info: JobInfo,
    pub state: JobState,
    pub transferred: u64,
    pub total: u64,
    pub speed: f64,
    /// Bytes that were already on the destination when the transfer continued.
    pub resumed_from: Option<u64>,
    pub finished: Option<DateTime<Local>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Success,
    Error,
}

pub struct LogLine {
    pub time: DateTime<Local>,
    pub level: Level,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Queue,
    Done,
    Failed,
    Log,
}

/// What the user asked for from the panel.
pub enum TransferAction {
    Cancel(JobId),
    CancelAll,
    Retry(JobId),
    RetryAll,
    TogglePause,
    /// Shrinks the panel to its tab bar (or expands it again).
    ToggleCollapsed,
    /// Removes finished jobs; failed ones are forgotten by the engine too.
    ClearFinished,
    /// Queue again the jobs interrupted when the app last closed.
    ResumeInterrupted,
    DiscardInterrupted,
}

pub struct TransfersPanel {
    pub jobs: BTreeMap<JobId, Job>,
    pub log: Vec<LogLine>,
    tab: Tab,
    pub paused: bool,
    /// Jobs from the previous session waiting for the user to resume or discard them.
    pub interrupted: usize,
    /// Only the tab bar is shown.
    pub collapsed: bool,
    last_speed_sample: Option<(Instant, u64)>,
    total_speed: f64,
}

impl Default for TransfersPanel {
    fn default() -> Self {
        Self {
            jobs: BTreeMap::new(),
            log: Vec::new(),
            tab: Tab::Queue,
            paused: false,
            interrupted: 0,
            collapsed: false,
            last_speed_sample: None,
            total_speed: 0.0,
        }
    }
}

impl TransfersPanel {
    pub fn log(&mut self, level: Level, text: impl Into<String>) {
        self.log.push(LogLine {
            time: Local::now(),
            level,
            text: text.into(),
        });
        if self.log.len() > 2000 {
            self.log.drain(..500);
        }
    }

    /// Applies an engine event. Returns a log message worth surfacing, if any.
    pub fn apply(&mut self, ev: TransferEvent) {
        match ev {
            TransferEvent::Queued(info) => {
                let total = info.size;
                self.jobs.insert(
                    info.id,
                    Job {
                        info,
                        state: JobState::Queued,
                        transferred: 0,
                        total,
                        speed: 0.0,
                        resumed_from: None,
                        finished: None,
                    },
                );
            }
            TransferEvent::Started { id } => {
                if let Some(j) = self.jobs.get_mut(&id) {
                    j.state = JobState::Running;
                }
            }
            TransferEvent::Progress {
                id,
                transferred,
                total,
                bytes_per_sec,
            } => {
                if let Some(j) = self.jobs.get_mut(&id) {
                    j.state = JobState::Running;
                    j.transferred = transferred;
                    j.total = total;
                    j.speed = bytes_per_sec;
                }
            }
            TransferEvent::Resumed { id, offset } => {
                if let Some(j) = self.jobs.get_mut(&id) {
                    j.state = JobState::Running;
                    j.resumed_from = Some(offset);
                    j.transferred = offset;
                    let name = j.info.name.clone();
                    self.log(
                        Level::Info,
                        t!("log.resumed", name = name, size = format::size(offset)),
                    );
                }
            }
            TransferEvent::Retrying {
                id,
                attempt,
                max_attempts,
                delay,
                error,
            } => {
                if let Some(j) = self.jobs.get_mut(&id) {
                    j.state = JobState::Retrying {
                        attempt,
                        max: max_attempts,
                        at: Instant::now() + delay,
                        error: error.clone(),
                    };
                    j.speed = 0.0;
                    let name = j.info.name.clone();
                    self.log(
                        Level::Error,
                        t!(
                            "log.retrying",
                            name = name,
                            error = error,
                            attempt = attempt,
                            max = max_attempts
                        ),
                    );
                }
            }
            TransferEvent::Completed { id, bytes } => {
                let mut msg = None;
                if let Some(j) = self.jobs.get_mut(&id) {
                    j.state = JobState::Done;
                    j.finished = Some(Local::now());
                    if !j.info.is_dir {
                        j.transferred = bytes;
                        j.total = j.total.max(bytes);
                        msg = Some(
                            t!(
                                match j.info.direction {
                                    Direction::Upload => "log.uploaded",
                                    Direction::Download => "log.downloaded",
                                },
                                name = j.info.name.clone(),
                                size = format::size(bytes)
                            )
                            .to_string(),
                        );
                    }
                }
                if let Some(m) = msg {
                    self.log(Level::Success, m);
                }
            }
            TransferEvent::Skipped { id, reason } => {
                if let Some(j) = self.jobs.get_mut(&id) {
                    j.state = JobState::Skipped(reason.clone());
                    j.finished = Some(Local::now());
                    let name = j.info.name.clone();
                    self.log(Level::Info, t!("log.skipped", name = name, reason = reason));
                }
            }
            TransferEvent::Failed { id, error } => {
                if let Some(j) = self.jobs.get_mut(&id) {
                    j.state = JobState::Failed(error.clone());
                    j.finished = Some(Local::now());
                    let name = j.info.name.clone();
                    self.log(Level::Error, t!("log.failed", name = name, error = error));
                }
            }
            TransferEvent::Cancelled { id } => {
                if let Some(j) = self.jobs.get_mut(&id) {
                    j.state = JobState::Cancelled;
                    j.finished = Some(Local::now());
                }
            }
            TransferEvent::Idle => {
                self.total_speed = 0.0;
                self.last_speed_sample = None;
            }
        }
    }

    fn counts(&self) -> (usize, usize, usize) {
        let mut active = 0;
        let mut done = 0;
        let mut failed = 0;
        for j in self
            .jobs
            .values()
            .filter(|j| !j.info.is_dir || j.state.is_active())
        {
            match j.state {
                JobState::Queued | JobState::Running | JobState::Retrying { .. } => active += 1,
                JobState::Done | JobState::Skipped(_) => done += 1,
                JobState::Failed(_) | JobState::Cancelled => failed += 1,
            }
        }
        (active, done, failed)
    }

    /// Aggregate throughput of running jobs.
    fn aggregate_speed(&mut self) -> f64 {
        let bytes: u64 = self.jobs.values().map(|j| j.transferred).sum();
        let now = Instant::now();
        match self.last_speed_sample {
            Some((t, b)) if now.duration_since(t).as_secs_f64() >= 0.5 => {
                let inst = (bytes.saturating_sub(b)) as f64 / now.duration_since(t).as_secs_f64();
                self.total_speed = self.total_speed * 0.5 + inst * 0.5;
                self.last_speed_sample = Some((now, bytes));
            }
            None => self.last_speed_sample = Some((now, bytes)),
            _ => {}
        }
        self.total_speed
    }

    /// Drops finished jobs from the list, returning the ids of the failed ones.
    pub fn clear_finished(&mut self) -> Vec<JobId> {
        let failed = self
            .jobs
            .iter()
            .filter(|(_, j)| matches!(j.state, JobState::Failed(_)))
            .map(|(id, _)| *id)
            .collect();
        self.jobs.retain(|_, j| j.state.is_active());
        failed
    }

    /// Failed (retryable) jobs shown in the panel.
    fn failed_ids(&self) -> Vec<JobId> {
        self.jobs
            .iter()
            .filter(|(_, j)| matches!(j.state, JobState::Failed(_)))
            .map(|(id, _)| *id)
            .collect()
    }

    pub fn ui(&mut self, ui: &mut Ui, p: &Palette) -> Vec<TransferAction> {
        let mut actions = Vec::new();
        let (active, done, failed) = self.counts();
        let speed = if active > 0 {
            self.aggregate_speed()
        } else {
            0.0
        };

        theme::card(p).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            egui::Frame::new()
                .inner_margin(egui::Margin {
                    left: 10,
                    right: 10,
                    top: 8,
                    bottom: 6,
                })
                .show(ui, |ui| {
                    let compact = ui.available_width() < 640.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        self.tab_button(
                            ui,
                            p,
                            compact,
                            Tab::Queue,
                            icons::ARROWS_LEFT_RIGHT,
                            &t!("transfers.queue"),
                            active,
                            p.accent,
                        );
                        self.tab_button(
                            ui,
                            p,
                            compact,
                            Tab::Done,
                            icons::CHECK_CIRCLE,
                            &t!("transfers.done"),
                            done,
                            p.success,
                        );
                        self.tab_button(
                            ui,
                            p,
                            compact,
                            Tab::Failed,
                            icons::WARNING_CIRCLE,
                            &t!("transfers.failed"),
                            failed,
                            p.danger,
                        );
                        self.tab_button(
                            ui,
                            p,
                            compact,
                            Tab::Log,
                            icons::LIST_BULLETS,
                            &t!("transfers.log"),
                            0,
                            p.text_muted,
                        );

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (icon, tip) = if self.collapsed {
                                (icons::CARET_UP, t!("transfers.expand"))
                            } else {
                                (icons::CARET_DOWN, t!("transfers.collapse"))
                            };
                            if theme::icon_button(ui, p, icon, &tip, true).clicked() {
                                actions.push(TransferAction::ToggleCollapsed);
                            }
                            if theme::icon_button(
                                ui,
                                p,
                                icons::BROOM,
                                &t!("transfers.clear"),
                                done + failed > 0,
                            )
                            .clicked()
                            {
                                actions.push(TransferAction::ClearFinished);
                            }
                            if self.tab == Tab::Failed
                                && theme::icon_button(
                                    ui,
                                    p,
                                    icons::ARROW_COUNTER_CLOCKWISE,
                                    &t!("transfers.retry_all"),
                                    !self.failed_ids().is_empty(),
                                )
                                .clicked()
                            {
                                actions.push(TransferAction::RetryAll);
                            }
                            if theme::icon_button(
                                ui,
                                p,
                                icons::X_CIRCLE,
                                &t!("transfers.cancel_all"),
                                active > 0,
                            )
                            .clicked()
                            {
                                actions.push(TransferAction::CancelAll);
                            }
                            let (icon, tip) = if self.paused {
                                (icons::PLAY, t!("transfers.resume"))
                            } else {
                                (icons::PAUSE, t!("transfers.pause"))
                            };
                            if theme::icon_button(ui, p, icon, &tip, true).clicked() {
                                actions.push(TransferAction::TogglePause);
                            }
                            if active > 0 {
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(format!(
                                        "{}  {}",
                                        icons::LIGHTNING,
                                        format::speed(speed)
                                    ))
                                    .font(theme::semibold(12.5))
                                    .color(p.accent),
                                );
                            }
                            if self.paused {
                                theme::badge(ui, &t!("transfers.paused"), p.warning);
                            }
                        });
                    });
                });
            if self.collapsed {
                return;
            }
            ui.painter().hline(
                ui.max_rect().x_range(),
                ui.cursor().top(),
                egui::Stroke::new(1.0, p.border),
            );

            if self.interrupted > 0 {
                self.interrupted_banner(ui, p, &mut actions);
            }
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .stick_to_bottom(self.tab == Tab::Log)
                .show(ui, |ui| {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| match self.tab {
                            Tab::Log => self.log_ui(ui, p),
                            tab => self.jobs_ui(ui, p, tab, &mut actions),
                        });
                });
        });
        actions
    }

    fn interrupted_banner(&self, ui: &mut Ui, p: &Palette, actions: &mut Vec<TransferAction>) {
        egui::Frame::new()
            .fill(Palette::tint(p.warning, 26))
            .inner_margin(egui::Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(icons::CLOCK_COUNTER_CLOCKWISE).color(p.warning));
                    let key = if self.interrupted == 1 {
                        "transfers.interrupted_one"
                    } else {
                        "transfers.interrupted"
                    };
                    ui.label(
                        RichText::new(t!(key, n = self.interrupted))
                            .size(12.5)
                            .color(p.text),
                    );
                    if theme::primary_button(
                        ui,
                        p,
                        format!("{}  {}", icons::PLAY, t!("transfers.resume_interrupted")),
                        true,
                    )
                    .clicked()
                    {
                        actions.push(TransferAction::ResumeInterrupted);
                    }
                    if theme::secondary_button(ui, p, t!("transfers.discard_interrupted")).clicked()
                    {
                        actions.push(TransferAction::DiscardInterrupted);
                    }
                });
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn tab_button(
        &mut self,
        ui: &mut Ui,
        p: &Palette,
        compact: bool,
        tab: Tab,
        icon: &str,
        label: &str,
        count: usize,
        color: Color32,
    ) {
        let selected = self.tab == tab;
        let text = if compact {
            icon.to_owned()
        } else {
            format!("{icon}  {label}")
        };
        let galley = ui.painter().layout_no_wrap(
            text,
            theme::semibold(12.5),
            if selected { p.text } else { p.text_muted },
        );
        let count_w = if count > 0 { 26.0 } else { 0.0 };
        let size = vec2(galley.size().x + 22.0 + count_w, 30.0);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        if selected {
            ui.painter().rect_filled(rect, 8.0, p.surface_alt);
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(rect, 8.0, Palette::tint(p.surface_alt, 160));
        }
        let text_pos = egui::pos2(rect.left() + 11.0, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(text_pos, galley.clone(), p.text);
        if count > 0 {
            let c = egui::Rect::from_center_size(
                egui::pos2(rect.left() + 11.0 + galley.size().x + 14.0, rect.center().y),
                vec2(22.0, 17.0),
            );
            ui.painter().rect_filled(c, 8.5, Palette::tint(color, 40));
            ui.painter().text(
                c.center(),
                egui::Align2::CENTER_CENTER,
                count.to_string(),
                theme::semibold(10.5),
                color,
            );
        }
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let resp = if compact {
            resp.on_hover_text(label)
        } else {
            resp
        };
        if resp.clicked() {
            self.tab = tab;
        }
    }

    fn jobs_ui(&self, ui: &mut Ui, p: &Palette, tab: Tab, actions: &mut Vec<TransferAction>) {
        let filtered: Vec<&Job> = self
            .jobs
            .values()
            .filter(|j| match tab {
                Tab::Queue => j.state.is_active(),
                Tab::Done => {
                    matches!(j.state, JobState::Done | JobState::Skipped(_)) && !j.info.is_dir
                }
                Tab::Failed => matches!(j.state, JobState::Failed(_) | JobState::Cancelled),
                Tab::Log => false,
            })
            .collect();
        if filtered.is_empty() {
            ui.add_space(18.0);
            ui.vertical_centered(|ui| {
                let (icon, text) = match tab {
                    Tab::Queue => (icons::TRAY, t!("transfers.empty_queue")),
                    Tab::Done => (icons::CHECK_CIRCLE, t!("transfers.empty_done")),
                    _ => (icons::SHIELD_CHECK, t!("transfers.empty_failed")),
                };
                ui.label(RichText::new(icon).size(26.0).color(p.text_faint));
                ui.label(RichText::new(text).color(p.text_muted));
            });
            return;
        }
        // Running first, then queued, newest finished first in history tabs.
        let mut ordered = filtered;
        if tab == Tab::Queue {
            ordered.sort_by_key(|j| (j.state == JobState::Queued, j.info.id));
        } else {
            ordered.reverse();
        }
        for job in ordered.into_iter().take(500) {
            self.job_row(ui, p, job, actions);
        }
    }

    fn job_row(&self, ui: &mut Ui, p: &Palette, job: &Job, actions: &mut Vec<TransferAction>) {
        let (dir_icon, dir_color) = match job.info.direction {
            Direction::Upload => (icons::UPLOAD_SIMPLE, p.accent),
            Direction::Download => (icons::DOWNLOAD_SIMPLE, p.success),
        };
        let resp = egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(8, 6))
            .corner_radius(10.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Direction bubble.
                    let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                    ui.painter()
                        .circle_filled(rect.center(), 15.0, Palette::tint(dir_color, 34));
                    let icon = if job.info.is_dir {
                        icons::FOLDER_SIMPLE
                    } else {
                        dir_icon
                    };
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        icon,
                        egui::FontId::proportional(15.0),
                        dir_color,
                    );
                    ui.add_space(4.0);

                    let right_w = 44.0;
                    let info_w = (ui.available_width() - right_w).max(120.0);
                    ui.allocate_ui(vec2(info_w, 34.0), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&job.info.name).font(theme::semibold(13.0)),
                                    )
                                    .truncate(),
                                );
                                let (arrow, target) = match job.info.direction {
                                    Direction::Upload => {
                                        (icons::ARROW_RIGHT, job.info.remote_path.clone())
                                    }
                                    Direction::Download => (
                                        icons::ARROW_LEFT,
                                        job.info.local_path.to_string_lossy().into_owned(),
                                    ),
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("{arrow} {target}"))
                                            .size(11.5)
                                            .color(p.text_faint),
                                    )
                                    .truncate(),
                                );
                            });
                            self.job_status(ui, p, job);
                        });
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let retryable = matches!(job.state, JobState::Failed(_));
                        let button = if job.state.is_active() {
                            Some((
                                icons::X,
                                t!("action.cancel"),
                                TransferAction::Cancel(job.info.id),
                            ))
                        } else if retryable {
                            Some((
                                icons::ARROW_COUNTER_CLOCKWISE,
                                t!("action.retry"),
                                TransferAction::Retry(job.info.id),
                            ))
                        } else {
                            None
                        };
                        if let Some((icon, tip, action)) = button
                            && theme::icon_button(ui, p, icon, &tip, true).clicked()
                        {
                            actions.push(action);
                        }
                    });
                });
            })
            .response;
        if resp.hovered() {
            ui.painter().rect_stroke(
                resp.rect,
                10.0,
                egui::Stroke::new(1.0, p.border),
                egui::StrokeKind::Inside,
            );
        }
    }

    fn job_status(&self, ui: &mut Ui, p: &Palette, job: &Job) {
        ui.horizontal(|ui| match &job.state {
            JobState::Queued => {
                ui.label(
                    RichText::new(t!("transfers.waiting"))
                        .size(11.5)
                        .color(p.text_muted),
                );
            }
            JobState::Running if job.info.is_dir => {
                ui.add(egui::Spinner::new().size(11.0).color(p.accent));
                ui.label(
                    RichText::new(t!("transfers.scanning"))
                        .size(11.5)
                        .color(p.text_muted),
                );
            }
            JobState::Retrying {
                attempt,
                max,
                at,
                error,
            } => {
                ui.label(
                    RichText::new(icons::ARROW_CLOCKWISE)
                        .color(p.warning)
                        .size(12.5),
                );
                let secs = at
                    .saturating_duration_since(Instant::now())
                    .as_secs_f32()
                    .ceil();
                ui.label(
                    RichText::new(t!(
                        "transfers.retrying",
                        secs = secs as u64,
                        attempt = attempt,
                        max = max
                    ))
                    .size(11.5)
                    .color(p.warning),
                );
                ui.add(
                    egui::Label::new(RichText::new(error).size(11.5).color(p.text_faint))
                        .truncate(),
                );
            }
            JobState::Running => {
                let frac = if job.total > 0 {
                    job.transferred as f32 / job.total as f32
                } else {
                    0.0
                };
                let bar_w = (ui.available_width() - 230.0).clamp(60.0, 420.0);
                theme::progress_bar(ui, p, frac, bar_w, p.accent);
                if job.resumed_from.is_some() {
                    ui.label(RichText::new(icons::ARROW_BEND_DOWN_RIGHT).color(p.success))
                        .on_hover_text(t!(
                            "transfers.resumed_hint",
                            size = format::size(job.resumed_from.unwrap_or(0))
                        ));
                }
                let eta = if job.speed > 0.0 {
                    format::duration((job.total.saturating_sub(job.transferred)) as f64 / job.speed)
                } else {
                    "–".into()
                };
                ui.label(
                    RichText::new(format!(
                        "{:.0}%  ·  {} / {}  ·  {}  ·  {}",
                        frac * 100.0,
                        format::size(job.transferred),
                        format::size(job.total),
                        format::speed(job.speed),
                        t!("transfers.eta", eta = eta)
                    ))
                    .size(11.5)
                    .color(p.text_muted),
                );
            }
            JobState::Done => {
                ui.label(
                    RichText::new(icons::CHECK_CIRCLE)
                        .color(p.success)
                        .size(12.5),
                );
                ui.label(
                    RichText::new(format!(
                        "{}  ·  {}  ·  {}",
                        format::size(job.total),
                        job.info.site_name,
                        job.finished.map(format::clock).unwrap_or_default()
                    ))
                    .size(11.5)
                    .color(p.text_muted),
                );
            }
            JobState::Skipped(reason) => {
                ui.label(
                    RichText::new(icons::ARROW_SQUARE_OUT)
                        .color(p.text_muted)
                        .size(12.5),
                );
                ui.label(
                    RichText::new(t!("transfers.skipped", reason = reason))
                        .size(11.5)
                        .color(p.text_muted),
                );
            }
            JobState::Failed(err) => {
                ui.label(
                    RichText::new(icons::WARNING_CIRCLE)
                        .color(p.danger)
                        .size(12.5),
                );
                ui.add(egui::Label::new(RichText::new(err).size(11.5).color(p.danger)).truncate());
            }
            JobState::Cancelled => {
                ui.label(
                    RichText::new(t!("transfers.cancelled"))
                        .size(11.5)
                        .color(p.text_muted),
                );
            }
        });
    }

    fn log_ui(&self, ui: &mut Ui, p: &Palette) {
        if self.log.is_empty() {
            ui.label(RichText::new(t!("transfers.empty_log")).color(p.text_muted));
            return;
        }
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.spacing_mut().interact_size.y = 20.0;
        for line in &self.log {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format::clock(line.time))
                        .font(egui::FontId::monospace(11.5))
                        .color(p.text_faint),
                );
                let (icon, color) = match line.level {
                    Level::Info => (icons::INFO, p.text_muted),
                    Level::Success => (icons::CHECK_CIRCLE, p.success),
                    Level::Error => (icons::X_CIRCLE, p.danger),
                };
                ui.label(RichText::new(icon).color(color));
                ui.add(egui::Label::new(RichText::new(&line.text).size(12.5)).wrap());
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn info(id: JobId) -> JobInfo {
        JobInfo {
            id,
            parent: None,
            name: format!("f{id}"),
            direction: Direction::Upload,
            local_path: PathBuf::from("x"),
            remote_path: "/x".into(),
            is_dir: false,
            size: 100,
            site_name: "s".into(),
        }
    }

    #[test]
    fn state_machine() {
        let mut panel = TransfersPanel::default();
        panel.apply(TransferEvent::Queued(info(1)));
        panel.apply(TransferEvent::Queued(info(2)));
        assert_eq!(panel.counts(), (2, 0, 0));
        panel.apply(TransferEvent::Started { id: 1 });
        panel.apply(TransferEvent::Progress {
            id: 1,
            transferred: 50,
            total: 100,
            bytes_per_sec: 10.0,
        });
        assert_eq!(panel.jobs[&1].transferred, 50);
        panel.apply(TransferEvent::Completed { id: 1, bytes: 100 });
        panel.apply(TransferEvent::Failed {
            id: 2,
            error: "boom".into(),
        });
        assert_eq!(panel.counts(), (0, 1, 1));
        assert!(panel.log.iter().any(|l| l.level == Level::Error));
        assert_eq!(panel.clear_finished(), vec![2]);
        assert!(panel.jobs.is_empty());
    }

    #[test]
    fn retrying_and_resumed_jobs_stay_active() {
        let mut panel = TransfersPanel::default();
        panel.apply(TransferEvent::Queued(info(1)));
        panel.apply(TransferEvent::Started { id: 1 });
        panel.apply(TransferEvent::Retrying {
            id: 1,
            attempt: 2,
            max_attempts: 5,
            delay: std::time::Duration::from_secs(3),
            error: "connection reset".into(),
        });
        assert!(matches!(
            panel.jobs[&1].state,
            JobState::Retrying {
                attempt: 2,
                max: 5,
                ..
            }
        ));
        assert_eq!(panel.counts(), (1, 0, 0));
        panel.apply(TransferEvent::Resumed { id: 1, offset: 40 });
        assert_eq!(panel.jobs[&1].state, JobState::Running);
        assert_eq!(panel.jobs[&1].transferred, 40);
        assert_eq!(panel.jobs[&1].resumed_from, Some(40));
    }
}
