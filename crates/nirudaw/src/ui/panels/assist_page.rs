//! 1.6.0 ui: Settings > ASSIST and the ASSIST panel (Ctrl+Alt+A). The
//! state and logic are in `ui/assist_ui.rs`; this draws them and turns
//! clicks into its calls.
use super::*;
use crate::assist::cards::{Card, CardState};
use crate::assist::recipes::Output;
use crate::assist::{Level, Scope};
use crate::ui::assist_ui::{self as au, Kind, Out, Page, Who};

/// A click in Settings > ASSIST or the ASSIST panel.
#[derive(Clone, Debug, PartialEq)]
pub enum AHit {
    Enable(bool),
    Level(Level),
    Scope(Scope),
    Cap(bool),
    Model(usize),
    Test,
    Fetch,
    Default(&'static str),
    UseAgent,
    Open,
    ToSettings,
    Page(Page),
    Recipe(usize),
    Ask,
    Send,
    Cancel,
    Audio,
    /// Card ids (the engine's).
    Ab(u32),
    Apply(u32),
    Skip(u32),
    Undo(u32),
    ApplyAll,
    UserMix,
    AiMix,
    EditRecipe(usize),
    NewRecipe,
    ReloadRecipes,
}

/// The settings tab with ASSIST.
pub(super) const ASSIST_TAB: u8 = 5;

/// `text` broken into lines that fit `w`.
pub(super) fn wrap(c: &mut Canvas, face: Face, size: f32, w: f32, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.lines() {
        let mut line = String::new();
        for word in para.split(' ') {
            let cand = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if !line.is_empty() && c.text_width(face, size, &cand, 0.0) > w {
                out.push(std::mem::take(&mut line));
                line = word.to_string();
            } else {
                line = cand;
            }
        }
        out.push(line);
    }
    out
}

fn level_text(l: Level) -> &'static str {
    match l {
        Level::Manual => "MANUAL: old school. ASSIST sends nothing and offers nothing.",
        Level::Step => {
            "STEP: help with one task at a time. Each change is a card you hear and apply."
        }
        Level::Full => "FULL: a whole mix setup proposed as cards, applied together into AI mix N.",
    }
}

fn caps_text(m: &niruai::ModelEntry) -> String {
    let mut v = Vec::new();
    if m.caps.tools {
        v.push("tools");
    }
    if m.caps.image_in {
        v.push("images");
    }
    if m.caps.audio_in {
        v.push("audio");
    }
    v.join(" ")
}

impl Panels {
    /// Settings shows its ASSIST tab.
    pub fn show_assist_tab(&mut self) {
        self.tab = ASSIST_TAB;
    }

    fn ahit(&mut self, r: R, h: AHit) {
        self.hit(r, Hit::Assist(h));
    }

    fn abtn(&mut self, c: &mut Canvas, r: R, pal: &Palette, label: &str, lit: bool, h: AHit) {
        w::button(c, r, pal, label, false, lit);
        self.ahit(r, h);
    }

    fn line(c: &mut Canvas, b: R, y: f32, pal: &Palette, col: Rgb, text: &str) {
        w::text_in(
            c,
            R::new(b.x, y, b.w, 14.0),
            Face::Sans,
            9.5,
            Align::Left,
            col,
            1.0,
            text,
        );
        let _ = pal;
    }

    /// Settings > ASSIST: the switch; the rest only while it is on.
    pub(super) fn draw_assist_settings(&mut self, c: &mut Canvas, b: R, mut y: f32, ctx: &Ctx) {
        let pal = ctx.pal;
        let on = self.assist.enabled();
        Self::section(c, b.x, y, pal, "Assist");
        y += 16.0;
        self.abtn(
            c,
            R::new(b.x, y, 90.0, 26.0),
            pal,
            "OFF",
            !on,
            AHit::Enable(false),
        );
        self.abtn(
            c,
            R::new(b.x + 94.0, y, 90.0, 26.0),
            pal,
            "ON",
            on,
            AHit::Enable(true),
        );
        if on {
            self.abtn(
                c,
                R::new(b.right() - 150.0, y, 150.0, 26.0),
                pal,
                "OPEN ASSIST",
                false,
                AHit::Open,
            );
        }
        y += 34.0;
        for l in [
            "An optional AI helper for questions, mixing and mastering. Off: nothing is",
            "sent anywhere, no program is started and NIRUDAW looks as it always has.",
        ] {
            Self::line(c, b, y, pal, pal.label, l);
            y += 15.0;
        }
        if !on {
            return;
        }
        y += 6.0;
        Self::section(c, b.x, y, pal, "Level");
        y += 16.0;
        let bw = (b.w - 8.0) / 3.0;
        for (i, l) in Level::ALL.iter().enumerate() {
            let lit = self.assist.settings.level == *l;
            self.abtn(
                c,
                R::new(b.x + i as f32 * (bw + 4.0), y, bw, 26.0),
                pal,
                l.label(),
                lit,
                AHit::Level(*l),
            );
        }
        y += 32.0;
        Self::line(
            c,
            b,
            y,
            pal,
            pal.text,
            level_text(self.assist.settings.level),
        );
        y += 22.0;
        Self::section(c, b.x, y, pal, "What a request may carry");
        y += 16.0;
        let audio_model = self
            .assist
            .shown_models()
            .iter()
            .any(|&i| self.assist.models.models[i].caps.audio_in);
        let mut scopes = vec![
            ("NUMBERS", Scope::Numbers),
            ("NAMES", Scope::Names),
            ("PLUGIN SETTINGS", Scope::PluginSettings),
            ("LYRICS", Scope::Lyrics),
        ];
        if audio_model {
            scopes.push(("AUDIO (ASKED)", Scope::Audio));
        }
        let sw = (b.w - 4.0 * (scopes.len() as f32 - 1.0)) / scopes.len() as f32;
        for (i, (label, s)) in scopes.iter().enumerate() {
            let lit = *s == Scope::Numbers || self.assist.settings.allow.contains(s);
            self.abtn(
                c,
                R::new(b.x + i as f32 * (sw + 4.0), y, sw, 24.0),
                pal,
                label,
                lit,
                AHit::Scope(*s),
            );
        }
        y += 30.0;
        Self::line(
            c,
            b,
            y,
            pal,
            pal.label,
            if audio_model {
                "Numbers always. Audio excerpts are asked for on each request."
            } else {
                "Numbers always (levels, pans, sends, plugins, loudness). No audio."
            },
        );
        y += 20.0;
        Self::section(c, b.x, y, pal, "Monthly cost cap");
        y += 16.0;
        self.abtn(
            c,
            R::new(b.x, y, 26.0, 24.0),
            pal,
            "-",
            false,
            AHit::Cap(false),
        );
        let cap = match self.assist.settings.monthly_cap {
            Some(c) => format!("${c:.0} A MONTH"),
            None => "NO CAP".into(),
        };
        w::text_in(
            c,
            R::new(b.x + 30.0, y, 110.0, 24.0),
            Face::Sans,
            10.0,
            Align::Center,
            pal.text,
            1.0,
            &cap,
        );
        self.abtn(
            c,
            R::new(b.x + 144.0, y, 26.0, 24.0),
            pal,
            "+",
            false,
            AHit::Cap(true),
        );
        w::text_in(
            c,
            R::new(b.x + 180.0, y, b.w - 180.0, 24.0),
            Face::Sans,
            9.5,
            Align::Left,
            pal.label,
            1.0,
            &format!(
                "API models: ${:.2} spent {}. Agent programs use your subscription.",
                self.assist.spend.usd,
                if self.assist.spend.month.is_empty() {
                    "this month".to_string()
                } else {
                    format!("in {}", self.assist.spend.month)
                }
            ),
        );
        y += 32.0;
        self.draw_assist_models(c, b, y, ctx);
    }

    fn draw_assist_models(&mut self, c: &mut Canvas, b: R, mut y: f32, ctx: &Ctx) {
        let pal = ctx.pal;
        Self::section(c, b.x, y, pal, "Models");
        y += 16.0;
        if let Some(e) = self.assist.models_err.clone() {
            Self::line(c, b, y, pal, pal.warn, &e);
            y += 16.0;
        }
        if let Some(a) = self.assist.agent_suggestion().map(|m| m.name.clone()) {
            Self::line(
                c,
                b,
                y,
                pal,
                pal.accent,
                &format!("No API key found. {a} is installed: ASSIST can run it on your own"),
            );
            y += 14.0;
            Self::line(
                c,
                b,
                y,
                pal,
                pal.accent,
                &format!("{a} subscription, no key needed. NIRUDAW never reads its login."),
            );
            self.abtn(
                c,
                R::new(b.right() - 120.0, y - 16.0, 120.0, 26.0),
                pal,
                &format!("USE {}", a.to_uppercase()),
                false,
                AHit::UseAgent,
            );
            y += 20.0;
        }
        let shown = self.assist.shown_models();
        let defaults: Vec<(String, String)> = self.assist.models.defaults.clone();
        let def_of = |name: &str| {
            defaults
                .iter()
                .filter(|(_, n)| n == name)
                .map(|(t, _)| t.to_uppercase())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let row_h = 20.0;
        let room = ((b.bottom() - y - 96.0) / row_h).floor().max(2.0) as usize;
        let sel = self.assist.sel_model.min(shown.len().saturating_sub(1));
        let first = sel.saturating_sub(room.saturating_sub(1));
        for (k, &i) in shown.iter().enumerate().skip(first).take(room) {
            let m = self.assist.models.models[i].clone();
            let r = R::new(b.x, y, b.w, row_h - 2.0);
            if k == sel {
                c.rect(r, pal.accent, 0.18);
            }
            let status = if m.provider.is_subscription() {
                "your subscription".to_string()
            } else if matches!(m.provider, niruai::Provider::Mock { .. }) {
                "mock".to_string()
            } else if m.has_key(&self.assist.dir) {
                "key file found".to_string()
            } else {
                "no key file".to_string()
            };
            w::text_in(
                c,
                R::new(r.x + 4.0, r.y, r.w * 0.36, r.h),
                Face::Sans,
                9.5,
                Align::Left,
                pal.text,
                1.0,
                &m.name,
            );
            w::text_in(
                c,
                R::new(r.x + r.w * 0.37, r.y, r.w * 0.22, r.h),
                Face::Sans,
                9.0,
                Align::Left,
                pal.label,
                1.0,
                &status,
            );
            w::text_in(
                c,
                R::new(r.x + r.w * 0.60, r.y, r.w * 0.18, r.h),
                Face::Sans,
                9.0,
                Align::Left,
                pal.label,
                1.0,
                &caps_text(&m),
            );
            w::text_in(
                c,
                R::new(r.x + r.w * 0.78, r.y, r.w * 0.22 - 4.0, r.h),
                Face::Sans,
                8.5,
                Align::Right,
                pal.accent,
                1.0,
                &def_of(&m.name),
            );
            self.ahit(r, AHit::Model(k));
            y += row_h;
        }
        if shown.len() > room {
            Self::line(
                c,
                b,
                y,
                pal,
                pal.label,
                &format!("{} of {} models (Up and Down pick)", room, shown.len()),
            );
            y += 14.0;
        }
        y += 6.0;
        let bw = (b.w - 4.0 * 4.0) / 5.0;
        let labels: [(&str, AHit); 5] = [
            ("TEST THIS MODEL", AHit::Test),
            ("FETCH MODELS", AHit::Fetch),
            ("FOR HELP", AHit::Default("help")),
            ("FOR MIX", AHit::Default("mix")),
            ("FOR MASTER", AHit::Default("master")),
        ];
        for (i, (l, h)) in labels.into_iter().enumerate() {
            self.abtn(
                c,
                R::new(b.x + i as f32 * (bw + 4.0), y, bw, 24.0),
                pal,
                l,
                false,
                h,
            );
        }
        y += 30.0;
        if !self.assist.test_line.is_empty() {
            let t = self.assist.test_line.clone();
            Self::line(c, b, y, pal, pal.text, &t);
            y += 15.0;
        }
        Self::line(
            c,
            b,
            y,
            pal,
            pal.label,
            "The list: ~/.config/nirudaw/assist/models.toml. API keys: one file each, chmod 600.",
        );
    }

    /// The ASSIST panel.
    pub(super) fn draw_assist(&mut self, c: &mut Canvas, b: R, st: &EngineState, ctx: &Ctx) {
        let pal = ctx.pal;
        let mut y = b.y;
        if !self.assist.enabled() || self.assist.settings.level == Level::Manual {
            Self::section(c, b.x, y, pal, "Assist");
            y += 16.0;
            let msg = if self.assist.enabled() {
                "Level MANUAL: ASSIST sends nothing and offers nothing. Choose STEP or FULL."
            } else {
                "ASSIST is off. Turn it on in Settings > ASSIST."
            };
            Self::line(c, b, y, pal, pal.text, msg);
            y += 24.0;
            self.abtn(
                c,
                R::new(b.x, y, 160.0, 26.0),
                pal,
                "SETTINGS",
                false,
                AHit::ToSettings,
            );
            return;
        }
        // Who answers.
        let lvl = self.assist.settings.level;
        let task = match self.assist.page {
            Page::Ask => "help",
            _ => "mix",
        };
        let who = match self.assist.model_for(task) {
            Some(m) if m.provider.is_subscription() => {
                format!("{}  ·  {} on your own subscription", lvl.label(), m.name)
            }
            Some(m) => format!("{}  ·  {}", lvl.label(), m.name),
            None => format!("{}  ·  no model", lvl.label()),
        };
        Self::line(c, b, y, pal, pal.label, &who);
        y += 20.0;
        if self.assist.prepared.is_some() {
            self.draw_assist_preview(c, R::new(b.x, y, b.w, b.bottom() - y), ctx);
            return;
        }
        let n_cards = st
            .assist
            .cards
            .iter()
            .filter(|c| matches!(c.state, CardState::Pending | CardState::Applied))
            .count();
        let pages = [
            ("ASK", Page::Ask),
            ("RECIPES", Page::Recipes),
            ("CARDS", Page::Cards),
        ];
        let tw = (b.w - 8.0) / 3.0;
        for (i, (l, p)) in pages.iter().enumerate() {
            let label = if *p == Page::Cards && n_cards > 0 {
                format!("{l} {n_cards}")
            } else {
                l.to_string()
            };
            let lit = self.assist.page == *p;
            self.abtn(
                c,
                R::new(b.x + i as f32 * (tw + 4.0), y, tw, 24.0),
                pal,
                &label,
                lit,
                AHit::Page(*p),
            );
        }
        y += 32.0;
        let foot = 64.0;
        let body = R::new(b.x, y, b.w, (b.bottom() - y - foot).max(40.0));
        match self.assist.page {
            Page::Ask => self.draw_assist_chat(c, body, ctx),
            Page::Recipes => self.draw_assist_recipes(c, body, ctx),
            Page::Cards => self.draw_assist_cards(c, body, st, ctx),
        }
        // The question or the recipe's goal, and the wait.
        let fy = b.bottom() - foot + 8.0;
        if let Some((m, t)) = self.assist.waiting() {
            Self::line(
                c,
                b,
                fy,
                pal,
                pal.accent,
                &format!("waiting for {m}... {:.0} s", t.as_secs_f32()),
            );
            self.abtn(
                c,
                R::new(b.right() - 90.0, fy - 6.0, 90.0, 24.0),
                pal,
                "CANCEL",
                false,
                AHit::Cancel,
            );
        } else {
            let hint = match self.assist.page {
                Page::Recipes => "The goal for the recipe (optional), then pick a recipe:",
                _ => "A question about NIRUDAW (Enter shows what will be sent):",
            };
            Self::line(c, b, fy, pal, pal.label, hint);
        }
        let fr = R::new(b.x, fy + 18.0, b.w - 96.0, 26.0);
        self.field(c, fr, pal, Field::Ask);
        if self.assist.page != Page::Recipes {
            self.abtn(
                c,
                R::new(b.right() - 90.0, fy + 18.0, 90.0, 26.0),
                pal,
                "ASK",
                false,
                AHit::Ask,
            );
        }
    }

    fn draw_assist_chat(&mut self, c: &mut Canvas, b: R, ctx: &Ctx) {
        let pal = ctx.pal;
        if self.assist.chat.is_empty() {
            let mut y = b.y;
            for l in [
                "Ask how to do something in NIRUDAW. The answer comes from the manual",
                "and the project's numbers. Nothing is sent before you have seen it.",
            ] {
                Self::line(c, b, y, pal, pal.label, l);
                y += 15.0;
            }
            return;
        }
        // The newest lines that fit, from the bottom up.
        let lh = 14.0;
        let mut rows: Vec<(Rgb, String)> = Vec::new();
        for l in &self.assist.chat {
            let (col, prefix) = match l.who {
                Who::You => (pal.accent, "YOU  "),
                Who::Assist => (pal.text, ""),
                Who::Note => (pal.label, "· "),
            };
            for (k, s) in wrap(c, Face::Sans, 9.5, b.w - 6.0, &l.text)
                .into_iter()
                .enumerate()
            {
                let s = if k == 0 { format!("{prefix}{s}") } else { s };
                rows.push((col, s));
            }
            rows.push((pal.label, String::new()));
        }
        let fit = (b.h / lh).floor() as usize;
        let start = rows.len().saturating_sub(fit);
        let mut y = b.y;
        for (col, s) in &rows[start..] {
            Self::line(c, b, y, pal, *col, s);
            y += lh;
        }
    }

    fn draw_assist_recipes(&mut self, c: &mut Canvas, b: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let mut y = b.y;
        let rows = self.assist.recipes.clone();
        for (i, r) in rows.iter().enumerate() {
            if y + 26.0 > b.bottom() {
                break;
            }
            let rr = R::new(b.x, y, b.w, 26.0);
            w::button(c, rr, pal, "", false, false);
            let what = match r.output {
                Output::Answer => "answer",
                Output::Advice => "advice",
                Output::Actions => "cards",
            };
            let src = match r.source {
                crate::assist::recipes::Source::Builtin => "",
                crate::assist::recipes::Source::User => "  ·  yours",
                crate::assist::recipes::Source::Project => "  ·  this project",
            };
            w::text_in(
                c,
                R::new(rr.x + 8.0, rr.y, rr.w * 0.6, rr.h),
                Face::Sans,
                10.0,
                Align::Left,
                pal.text,
                1.0,
                &r.name,
            );
            w::text_in(
                c,
                R::new(rr.x + rr.w * 0.6, rr.y, rr.w * 0.4 - 70.0, rr.h),
                Face::Sans,
                9.0,
                Align::Right,
                pal.label,
                1.0,
                &format!("{} model, {what}{src}", r.default_task),
            );
            // The row first: the EDIT button on it wins its own area.
            self.ahit(rr, AHit::Recipe(i));
            self.abtn(
                c,
                R::new(rr.right() - 58.0, rr.y + 3.0, 54.0, 20.0),
                pal,
                "EDIT",
                false,
                AHit::EditRecipe(i),
            );
            y += 30.0;
            if y + 26.0 + 34.0 > b.bottom() && i + 1 < rows.len() {
                Self::line(
                    c,
                    b,
                    y,
                    pal,
                    pal.label,
                    &format!(
                        "{} more recipes (a taller window shows them)",
                        rows.len() - i - 1
                    ),
                );
                y += 16.0;
                break;
            }
        }
        for e in self.assist.recipe_errs.clone() {
            if y + 14.0 > b.bottom() {
                break;
            }
            Self::line(c, b, y, pal, pal.warn, &e);
            y += 14.0;
        }
        if y + 26.0 <= b.bottom() {
            self.abtn(
                c,
                R::new(b.x, y, 120.0, 24.0),
                pal,
                "NEW RECIPE",
                false,
                AHit::NewRecipe,
            );
            self.abtn(
                c,
                R::new(b.x + 124.0, y, 90.0, 24.0),
                pal,
                "RELOAD",
                false,
                AHit::ReloadRecipes,
            );
            y += 30.0;
        }
        if y + 14.0 < b.bottom() {
            Self::line(
                c,
                b,
                y,
                pal,
                pal.label,
                "EDIT opens the file (a built-in is copied to ~/.config/nirudaw/assist/recipes first); RELOAD reads them again.",
            );
        }
    }

    fn draw_assist_cards(&mut self, c: &mut Canvas, b: R, st: &EngineState, ctx: &Ctx) {
        let pal = ctx.pal;
        let mut y = b.y;
        let cards: Vec<Card> = st
            .assist
            .cards
            .iter()
            .filter(|c| c.state != CardState::Dismissed)
            .cloned()
            .collect();
        if cards.is_empty() {
            Self::line(
                c,
                b,
                y,
                pal,
                pal.label,
                "No cards yet: run a recipe such as Mix check (RECIPES).",
            );
            return;
        }
        let full = self.assist.settings.level == Level::Full;
        let pending = cards.iter().any(|c| c.state == CardState::Pending);
        let mix = st.assist.ai_mix;
        let mut x = b.x;
        if full && pending {
            let label = match mix {
                Some(n) => format!("APPLY ALL INTO AI MIX {n}"),
                None => "APPLY ALL INTO A NEW AI MIX".to_string(),
            };
            let bw = (b.w * 0.5).min(260.0);
            self.abtn(
                c,
                R::new(x, y, bw, 26.0),
                pal,
                &label,
                false,
                AHit::ApplyAll,
            );
            x += bw + 4.0;
        }
        if st.assist.user_mix.is_some() {
            self.abtn(
                c,
                R::new(x, y, 100.0, 26.0),
                pal,
                "USER MIX",
                self.assist.on_user_mix,
                AHit::UserMix,
            );
            x += 104.0;
            if let Some(n) = mix {
                self.abtn(
                    c,
                    R::new(x, y, 100.0, 26.0),
                    pal,
                    &format!("AI MIX {n}"),
                    !self.assist.on_user_mix,
                    AHit::AiMix,
                );
            }
        }
        if x > b.x || st.assist.user_mix.is_some() {
            y += 32.0;
        }
        if !st.status.playing {
            Self::line(
                c,
                b,
                y,
                pal,
                pal.label,
                "Press play to hear A/B: B is level matched once both sides were measured.",
            );
            y += 18.0;
        }
        for (i, card) in cards.iter().enumerate() {
            let reason = wrap(c, Face::Sans, 9.5, b.w - 12.0, &card.reason);
            let checks = if card.check.is_empty() { 0.0 } else { 14.0 };
            let h = 14.0 * (reason.len().min(3) as f32) + 14.0 + checks + 34.0 + 14.0;
            if y + h > b.bottom() {
                Self::line(
                    c,
                    b,
                    y,
                    pal,
                    pal.label,
                    &format!("{} more (APPLY or SKIP the cards above)", cards.len() - i),
                );
                break;
            }
            let r = R::new(b.x, y, b.w, h - 6.0);
            w::well(c, r, pal);
            let mut ly = y + 4.0;
            let inner = R::new(b.x + 6.0, 0.0, b.w - 12.0, 0.0);
            for l in reason.iter().take(3) {
                Self::line(c, inner, ly, pal, pal.text, l);
                ly += 14.0;
            }
            let (ch, col) = if card.state == CardState::Stale {
                (
                    format!("no longer fits the project: {}", card.lines.join("; ")),
                    pal.warn,
                )
            } else {
                (card.lines.join("; "), pal.accent)
            };
            Self::line(c, inner, ly, pal, col, &ch);
            ly += 14.0;
            if !card.check.is_empty() {
                Self::line(
                    c,
                    inner,
                    ly,
                    pal,
                    pal.warn,
                    &format!("THE METERS DISAGREE: {}", card.check.join("; ")),
                );
                ly += 14.0;
            }
            ly += 2.0;
            let ab = self.assist.ab_state(card.id).cloned();
            let state = match card.state {
                CardState::Pending => match &ab {
                    Some(a) if a.comparing => match a.trim_db {
                        Some(t) => format!("HEARING B, LEVEL MATCHED ({t:+.1} dB)"),
                        None => "HEARING B, MEASURING".into(),
                    },
                    Some(a) => match a.lufs_a {
                        Some(l) => format!("HEARING A ({l:.1} LUFS)"),
                        None => "HEARING A, MEASURING".into(),
                    },
                    None => String::new(),
                },
                CardState::Applied => match au::change_text(card, ctx.project) {
                    Some(t) => format!("APPLIED: {t}"),
                    None => match mix {
                        Some(n) => format!("APPLIED IN AI MIX {n}, MEASURING"),
                        None => "APPLIED, MEASURING".into(),
                    },
                },
                CardState::Stale => "STALE".into(),
                CardState::Dismissed => "SKIPPED".into(),
            };
            let from = if state.is_empty() {
                card.model.clone()
            } else if card.model.is_empty() {
                String::new()
            } else {
                format!("{}  ·  ", card.model)
            };
            let bw = 64.0;
            let bx = b.right() - 6.0 - 3.0 * bw - 8.0;
            w::text_in(
                c,
                R::new(inner.x, ly, (bx - inner.x - 6.0).max(10.0), 22.0),
                Face::Sans,
                8.5,
                Align::Left,
                pal.label,
                1.0,
                &format!("{from}{state}"),
            );
            let comparing = ab.as_ref().is_some_and(|a| a.comparing);
            let items: Vec<(&str, bool, AHit)> = match card.state {
                CardState::Pending => vec![
                    ("A/B", comparing, AHit::Ab(card.id)),
                    ("APPLY", false, AHit::Apply(card.id)),
                    ("SKIP", false, AHit::Skip(card.id)),
                ],
                CardState::Applied => vec![("UNDO", false, AHit::Undo(card.id))],
                _ => vec![("SKIP", false, AHit::Skip(card.id))],
            };
            let k0 = 3 - items.len();
            for (k, (l, lit, h)) in items.into_iter().enumerate() {
                self.abtn(
                    c,
                    R::new(bx + (k0 + k) as f32 * (bw + 4.0), ly, bw, 22.0),
                    pal,
                    l,
                    lit,
                    h,
                );
            }
            y += h;
        }
    }

    fn draw_assist_preview(&mut self, c: &mut Canvas, b: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let Some(p) = self.assist.prepared.clone() else {
            return;
        };
        let mut y = b.y;
        Self::section(c, b.x, y, pal, "What will be sent");
        y += 16.0;
        let cost = if p.entry.provider.is_subscription() {
            "on your own subscription (no cost here)".to_string()
        } else {
            match self.assist.estimate() {
                Some(e) => format!("about ${e:.3}"),
                None => "cost unknown (no price in the model list)".into(),
            }
        };
        Self::line(
            c,
            b,
            y,
            pal,
            pal.text,
            &format!(
                "To {}: {:.1} KB, {cost}",
                p.entry.name,
                p.bytes as f64 / 1024.0
            ),
        );
        y += 15.0;
        Self::line(c, b, y, pal, pal.label, &p.out.preview_text);
        y += 15.0;
        if let Some(a) = &p.audio {
            Self::line(
                c,
                b,
                y,
                pal,
                pal.accent,
                &format!("{a}: approved for this request only"),
            );
            y += 15.0;
        }
        if let Some(why) = self.assist.blocked() {
            Self::line(c, b, y, pal, pal.warn, &why);
            y += 15.0;
        }
        let foot = 40.0;
        let well = R::new(b.x, y + 4.0, b.w, (b.bottom() - y - foot - 8.0).max(30.0));
        w::well(c, well, pal);
        let lines = wrap(c, Face::Mono, 8.5, well.w - 12.0, &p.text);
        let lh = 11.5;
        let fit = ((well.h - 8.0) / lh).floor().max(1.0) as usize;
        let max_scroll = lines.len().saturating_sub(fit);
        self.assist.preview_scroll = self.assist.preview_scroll.min(max_scroll);
        let mut ly = well.y + 4.0;
        for l in lines.iter().skip(self.assist.preview_scroll).take(fit) {
            w::text_in(
                c,
                R::new(well.x + 6.0, ly, well.w - 12.0, lh),
                Face::Mono,
                8.5,
                Align::Left,
                pal.text,
                0.9,
                l,
            );
            ly += lh;
        }
        let fy = b.bottom() - foot + 8.0;
        w::text_in(
            c,
            R::new(b.x, fy, 150.0, 26.0),
            Face::Sans,
            8.5,
            Align::Left,
            pal.label,
            1.0,
            &format!(
                "lines {}-{} of {} (wheel)",
                self.assist.preview_scroll + 1,
                (self.assist.preview_scroll + fit).min(lines.len()),
                lines.len()
            ),
        );
        let mut x = b.right() - 90.0;
        self.abtn(c, R::new(x, fy, 90.0, 26.0), pal, "SEND", false, AHit::Send);
        x -= 94.0;
        self.abtn(
            c,
            R::new(x, fy, 90.0, 26.0),
            pal,
            "CANCEL",
            false,
            AHit::Cancel,
        );
        if p.entry.caps.audio_in {
            x -= 134.0;
            self.abtn(
                c,
                R::new(x, fy, 130.0, 26.0),
                pal,
                "WITH AUDIO EXCERPT",
                p.audio.is_some(),
                AHit::Audio,
            );
        }
    }

    /// A click in ASSIST.
    pub(super) fn assist_hit(
        &mut self,
        h: AHit,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) {
        let dir = Some(ctx.dir);
        let outs: Vec<Out> = match h {
            AHit::Enable(on) => {
                let v = self.assist.set_enabled(on, dir);
                out.push(PanelOut::Say(
                    if on {
                        "ASSIST on: Ctrl+Alt+A opens it".into()
                    } else {
                        "ASSIST off: nothing is sent".into()
                    },
                    false,
                ));
                v
            }
            AHit::Level(l) => self.assist.set_level(l),
            AHit::Scope(s) => self.assist.toggle_scope(s),
            AHit::Cap(up) => self.assist.step_cap(up),
            AHit::Model(k) => {
                self.assist.sel_model = k;
                self.assist.test_line.clear();
                Vec::new()
            }
            AHit::Test => self.assist.test_model(),
            AHit::Fetch => self.assist.fetch_models(),
            AHit::Default(task) => match self.assist.selected_entry().map(|m| m.name.clone()) {
                Some(n) => self.assist.set_default(task, &n),
                None => Vec::new(),
            },
            AHit::UseAgent => self.assist.use_agent(),
            AHit::Open => {
                out.push(PanelOut::OpenAssist);
                Vec::new()
            }
            AHit::ToSettings => {
                self.show(PanelKind::Settings, false);
                self.tab = ASSIST_TAB;
                Vec::new()
            }
            AHit::Page(p) => {
                self.assist.page = p;
                self.focus = (p != Page::Cards).then_some(Field::Ask);
                Vec::new()
            }
            AHit::Recipe(i) => {
                let r = self.assist.recipes.get(i).map(|r| (r.id.clone(), r.output));
                if let Some((id, o)) = r {
                    let input = self.ask.text().to_string();
                    match self
                        .assist
                        .prepare(Kind::Recipe(id, o), &input, ctx.project)
                    {
                        Ok(()) => self.ask.set_text(""),
                        Err(e) => out.push(PanelOut::Say(e, true)),
                    }
                }
                Vec::new()
            }
            AHit::Ask => {
                self.assist_ask(ctx, out);
                Vec::new()
            }
            AHit::Send => {
                let v = self.assist.send(&st.assist);
                self.assist.page = match self.assist.page {
                    Page::Recipes => Page::Ask,
                    p => p,
                };
                v
            }
            AHit::Cancel => {
                self.assist.cancel();
                Vec::new()
            }
            AHit::Audio => self.assist.toggle_audio(ctx.project, ctx.dir),
            AHit::Ab(id) => self.assist.ab(id, &st.assist, ctx.project),
            AHit::Apply(id) => self.assist.apply(id),
            AHit::Skip(id) => self.assist.skip(id),
            AHit::Undo(id) => self.assist.undo(id),
            AHit::ApplyAll => self.assist.apply_all(),
            AHit::UserMix => self.assist.user_mix(),
            AHit::AiMix => self.assist.ai_mix(&st.assist),
            AHit::EditRecipe(i) => {
                match self
                    .assist
                    .recipe_file(i, &crate::assist::recipes::user_dir())
                {
                    Ok(f) => {
                        crate::ui::clipmenu::open_file(&f);
                        out.push(PanelOut::Say(
                            format!("{} opened: RELOAD after saving it", f.display()),
                            false,
                        ));
                    }
                    Err(e) => out.push(PanelOut::Say(format!("recipe: {e}"), true)),
                }
                Vec::new()
            }
            AHit::NewRecipe => {
                match self.assist.new_recipe(&crate::assist::recipes::user_dir()) {
                    Ok(f) => {
                        crate::ui::clipmenu::open_file(&f);
                        out.push(PanelOut::Say(
                            format!("{} made: RELOAD after saving it", f.display()),
                            false,
                        ));
                    }
                    Err(e) => out.push(PanelOut::Say(format!("recipe: {e}"), true)),
                }
                Vec::new()
            }
            AHit::ReloadRecipes => {
                self.assist.load_lists(Some(ctx.dir));
                out.push(PanelOut::Say(
                    format!("{} recipes", self.assist.recipes.len()),
                    false,
                ));
                Vec::new()
            }
        };
        assist_outs(outs, out);
    }

    /// ASK (or Enter in the question field): show what will be sent.
    pub(super) fn assist_ask(&mut self, ctx: &Ctx, out: &mut Vec<PanelOut>) {
        let q = self.ask.text().trim().to_string();
        match self.assist.prepare(Kind::Ask, &q, ctx.project) {
            Ok(()) => {
                self.assist.chat.push(au::Line {
                    who: Who::You,
                    text: q,
                });
                self.ask.set_text("");
                self.focus = None;
            }
            Err(e) => out.push(PanelOut::Say(e, true)),
        }
    }
}

/// ASSIST's outputs as the panel's.
pub fn assist_outs(v: Vec<Out>, out: &mut Vec<PanelOut>) {
    for o in v {
        out.push(match o {
            Out::Send(m) => PanelOut::Send(m),
            Out::Op(op) => PanelOut::Op(op),
            Out::Say(s, e) => PanelOut::Say(s, e),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::assist_ui::AssistUi;
    use crate::ui::edit_tests::{demo, tmpdir, Fx};
    use niruaudio::gui::canvas::Fonts;

    const FIXTURE: &str = r#"{"schema_version": 1, "model": "mock", "replies": [
     {"text": "Press L for the loop, then Ctrl+Alt+P to punch in at the loop's start.\nThe take records only inside the punch range.",
      "usage": {"input_tokens": 2400, "output_tokens": 80}},
     {"text": "The drone covers the melody around 200 Hz, and the melody is a little hot.",
      "tool_calls": [
       {"id": "c1", "name": "propose_ops", "arguments": {"schema_version": 1,
         "reason": "The drone sits on top of the melody in the low mids: 3 dB down lets the melody speak without losing the weight.",
         "ops": [{"op": "set_volume", "track": 1, "db": -3.0}]}},
       {"id": "c2", "name": "propose_ops", "arguments": {"schema_version": 1,
         "reason": "Move the melody a little left so it does not share the centre with the drone.",
         "ops": [{"op": "set_pan", "track": 2, "pan": -0.2}]}},
       {"id": "c3", "name": "propose_ops", "arguments": {"schema_version": 1,
         "reason": "Bad: a track that does not exist.",
         "ops": [{"op": "set_volume", "track": 77, "db": -1.0}]}}
      ],
      "usage": {"input_tokens": 1800, "output_tokens": 300}}
    ]}"#;

    fn assist_on(d: &std::path::Path, level: Level) -> AssistUi {
        let fixture = d.join("fixture.json");
        std::fs::write(&fixture, FIXTURE).unwrap();
        let mut a = AssistUi::new();
        a.dir = d.join("assist");
        a.settings.enabled = true;
        a.settings.level = level;
        a.models = niruai::ModelList::parse(&format!(
            "schema = 1\n[defaults]\nhelp = \"Mock\"\nmix = \"Mock\"\nmaster = \"Claude Sonnet 5.5\"\n\n[[model]]\nname = \"Mock\"\nprovider = \"mock\"\nfixture = \"{}\"\ntools = true\nprice_in = 3.0\nprice_out = 15.0\n\n{}",
            fixture.display(),
            crate::assist::DEFAULT_MODELS
                .split_once("[[model]]")
                .map(|(_, r)| format!("[[model]]{r}"))
                .unwrap_or_default()
        ))
        .unwrap();
        a.refresh_usable();
        a.recipes = crate::assist::recipes::load_all(None).0;
        a
    }

    fn draw(p: &mut Panels, fx: &Fx, st: &EngineState, w: u32, h: u32) -> tiny_skia::Pixmap {
        let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
        pm.fill(tiny_skia::Color::from_rgba8(30, 28, 26, 255));
        let mut fonts = Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        let r = p.rect_at(R::new(0.0, 50.0, w as f32, h as f32 - 50.0), 1.0);
        p.draw(&mut c, r, st, &fx.ctx());
        drop(c);
        pm
    }

    fn swallowed(p: &Panels) -> Vec<String> {
        let mut bad = Vec::new();
        for (i, (a, ha)) in p.hits.iter().enumerate() {
            for (b, hb) in p.hits.iter().skip(i + 1) {
                if ha != hb && b.contains(a.cx(), a.cy()) && b.w * b.h > a.w * a.h {
                    bad.push(format!("{ha:?} under {hb:?}"));
                }
            }
        }
        bad
    }

    fn wait(a: &mut AssistUi, fx: &Fx) {
        let t = std::time::Instant::now();
        while a.waiting().is_some() && t.elapsed() < std::time::Duration::from_secs(5) {
            a.poll(&fx.p, &fx.st, &Default::default());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// The states the pictures and the hit test go through, each with
    /// the engine's state it is drawn against.
    fn states(d: &std::path::Path, fx: &Fx) -> Vec<(&'static str, Panels, EngineState)> {
        let mut v = Vec::new();
        let est = EngineState::default;
        let mut p = Panels::new();
        p.show(PanelKind::Settings, false);
        p.show_assist_tab();
        v.push(("settings-off", p, est()));
        let mut p = Panels::new();
        p.assist = assist_on(d, Level::Step);
        p.show(PanelKind::Settings, false);
        p.show_assist_tab();
        v.push(("settings-on", p, est()));
        let mut p = Panels::new();
        p.assist = assist_on(d, Level::Step);
        p.show(PanelKind::Assist, false);
        v.push(("panel-empty", p, est()));
        let mut p = Panels::new();
        p.assist = assist_on(d, Level::Step);
        p.show(PanelKind::Assist, false);
        p.ask.set_text("how do I punch in on a loop");
        p.assist_ask(&fx.ctx(), &mut Vec::new());
        v.push(("preview", p, est()));
        let mut p = Panels::new();
        p.assist = assist_on(d, Level::Step);
        p.show(PanelKind::Assist, false);
        p.ask.set_text("how do I punch in on a loop");
        p.assist_ask(&fx.ctx(), &mut Vec::new());
        p.assist.send(&Default::default());
        wait(&mut p.assist, fx);
        v.push(("chat", p, est()));
        let mut p = Panels::new();
        p.assist = assist_on(d, Level::Full);
        p.show(PanelKind::Assist, false);
        p.assist.page = Page::Recipes;
        v.push(("recipes", p, est()));
        // The engine's cards: one applied and re-measured (the meters
        // disagree a little), one heard as B, one pending.
        let mut p = Panels::new();
        p.assist = assist_on(d, Level::Full);
        p.show(PanelKind::Assist, false);
        p.assist.page = Page::Cards;
        let reply = niruai::Fixture::parse(FIXTURE).unwrap().replies[1]
            .reply
            .clone();
        let mut cards = crate::assist::cards::Cards::default();
        for c in reply.tool_calls.iter().take(2) {
            let prop = crate::assist::tools::Proposal::parse(&c.arguments.to_json()).unwrap();
            cards.add(&fx.p, prop, "assist", "Claude Sonnet 5.5");
        }
        let prop = crate::assist::tools::Proposal::parse(
            r#"{"schema_version": 1, "reason": "The master is a little hot for streaming: 1 dB down.", "ops": [{"op": "change_master_volume", "delta_db": -1.0}]}"#,
        )
        .unwrap();
        cards.add(&fx.p, prop, "assist", "Claude Sonnet 5.5");
        let mut st = EngineState::default();
        st.status.playing = true;
        st.assist.cards = cards.list;
        st.assist.ai_mix = Some(1);
        st.assist.user_mix = Some("20261224-150000.json".into());
        {
            let c = &mut st.assist.cards[0];
            c.state = CardState::Applied;
            c.version = Some("ai-mix-1-20261224-150100.json".into());
            c.change = Some(serde_json::json!({"lufs": -0.6, "true_peak": -0.9,
                "masking": [{"a": 1, "b": 2, "band": "low mid", "before": 6.4, "after": 2.2}]}));
            c.check = vec!["DRONE: meant -3.0 dB, measured -1.2 dB".into()];
        }
        let id = st.assist.cards[1].id;
        let _ = p.assist.ab(id, &st.assist, &fx.p);
        p.assist.ab[0].lufs_a = Some(-14.2);
        p.assist.ab[0].trim_db = Some(1.8);
        v.push(("cards-full", p, st));
        let mut p = Panels::new();
        p.assist = assist_on(d, Level::Manual);
        p.show(PanelKind::Assist, false);
        v.push(("panel-manual", p, est()));
        v
    }

    #[test]
    fn no_assist_button_hides_under_another() {
        let d = tmpdir("assist-page-hits");
        let fx = demo(&d);
        let mut bad = Vec::new();
        for (name, mut p, st) in states(&d, &fx) {
            for (w, h) in [(1920, 1080), (1366, 768)] {
                draw(&mut p, &fx, &st, w, h);
                bad.extend(
                    swallowed(&p)
                        .into_iter()
                        .map(|b| format!("{name} {w}: {b}")),
                );
                // Everything drawn stays inside the panel.
                let r = p.rect_at(R::new(0.0, 50.0, w as f32, h as f32 - 50.0), 1.0);
                for (hr, hh) in &p.hits {
                    if hr.right() > r.right() + 0.5 || hr.bottom() > r.bottom() + 0.5 {
                        bad.push(format!("{name} {w}: {hh:?} outside the panel"));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    fn off_the_tab_shows_only_the_switch() {
        let d = tmpdir("assist-page-off");
        let fx = demo(&d);
        let (_, mut p, _) = states(&d, &fx).remove(0);
        draw(&mut p, &fx, &EngineState::default(), 1366, 768);
        let assist: Vec<&Hit> = p
            .hits
            .iter()
            .map(|(_, h)| h)
            .filter(|h| matches!(h, Hit::Assist(_)))
            .collect();
        assert_eq!(
            assist,
            [
                &Hit::Assist(AHit::Enable(false)),
                &Hit::Assist(AHit::Enable(true))
            ]
        );
    }

    #[test]
    fn the_panel_draws_in_a_frame_at_1080p() {
        let d = tmpdir("assist-page-time");
        let fx = demo(&d);
        let mut worst = std::time::Duration::ZERO;
        for (_, mut p, st) in states(&d, &fx) {
            draw(&mut p, &fx, &st, 1920, 1080);
            let t = std::time::Instant::now();
            draw(&mut p, &fx, &st, 1920, 1080);
            worst = worst.max(t.elapsed());
        }
        // A debug build on a loaded machine is far slower than release;
        // the release numbers are in the fork report.
        assert!(worst < std::time::Duration::from_millis(400), "{worst:?}");
    }

    /// Pictures of every state (`NIRUDAW_SHOTS=DIR cargo test --release
    /// assist_pictures -- --ignored`), with the draw times.
    #[test]
    #[ignore]
    fn assist_pictures() {
        let out = std::path::PathBuf::from(
            std::env::var("NIRUDAW_SHOTS").unwrap_or_else(|_| "/tmp/assist-shots".into()),
        );
        std::fs::create_dir_all(&out).unwrap();
        let d = tmpdir("assist-page-shots");
        let fx = demo(&d);
        for (name, mut p, mut st) in states(&d, &fx) {
            st.status.playing = true;
            for (w, h) in [(1920u32, 1080u32), (1366, 768)] {
                draw(&mut p, &fx, &st, w, h);
                let mut times = Vec::new();
                let mut pm = None;
                for _ in 0..20 {
                    let t = std::time::Instant::now();
                    pm = Some(draw(&mut p, &fx, &st, w, h));
                    times.push(t.elapsed().as_secs_f64() * 1000.0);
                }
                times.sort_by(f64::total_cmp);
                println!(
                    "{name} {w}x{h}: p50 {:.2} ms, max {:.2} ms",
                    times[10], times[19]
                );
                pm.unwrap()
                    .save_png(out.join(format!("{name}-{w}x{h}.png")))
                    .unwrap();
            }
        }
    }
}
