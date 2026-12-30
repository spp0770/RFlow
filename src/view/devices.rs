//! Header selection, grouping and confirmation.
use super::*;

impl View<'_> {
    pub(super) fn devices(&mut self) {
        let (a, c) = (self.a, self.c);
        let panel = if a.groups.menu.is_some() {
            [135., 83., ASSIGN_WIDTH, 586.]
        } else {
            [75., 83., PICKER_WIDTH, 586.]
        };
        self.panel(panel);
        self.zones.push((panel, Nothing));
        if let Some(scan) = &a.scan
            && let Some(id) = a.groups.menu
        {
            c.head([161., 103., 702., 42.], "CHOOSE A CURVE", 24., FG, LEFT);
            c.text(
                [164., 151., 705., 31.],
                &scan.fans[id].name,
                17.,
                MINT,
                true,
                LEFT,
            );
            c.text([164.,185.,705.,26.],"Pick a shared curve to run fans together, or an unused curve for independent control.",15.,DIM,false,LEFT);
            for k in 0..crate::worker::MAX_FANS {
                let x = 164. + 360. * (k % 2) as f32;
                let y = 231. + 88. * (k / 2) as f32;
                let b = [x, y, 350., 79.];
                let on = a.groups.group(id) == Some(k);
                let mut names = a
                    .groups
                    .picks
                    .iter()
                    .filter(|p| p.1 == k)
                    .map(|p| scan.fans[p.0].name.as_str());
                let name = match names.next() {
                    Some(first) => {
                        let n = names.count();
                        if n > 0 {
                            format!("{} fans sharing this curve", n + 1)
                        } else {
                            first.to_string()
                        }
                    }
                    None => "Unused".to_string(),
                };
                c.tab(
                    b,
                    if on {
                        DEEP
                    } else if a.hover == Assign(k) {
                        LIT
                    } else {
                        EDGE
                    },
                );
                c.text(
                    [x + 15., y + 7., 316., 31.],
                    &format!("Curve {}", k + 1),
                    16.,
                    if on { MINT } else { FG },
                    true,
                    LEFT,
                );
                c.text([x + 15., y + 38., 316., 28.], &name, 14., DIM, false, LEFT);
                self.zones.push((b, Assign(k)));
            }
            self.button([163., 608., 108., 38.], "Back", Cancel, EDGE);
            return;
        }
        c.head([102., 103., 580., 42.], "CHOOSE FANS", 24., FG, LEFT);
        self.button([105., 608., 108., 38.], "Cancel", Cancel, EDGE);
        let Some(s) = a.scan.as_ref().filter(|s| s.ready) else {
            c.text(
                [165., 193., 705., 44.],
                "Checking fans and temperature sensors…",
                15.,
                DIM,
                false,
                CENTER,
            );
            return;
        };
        let count = a.groups.picks.len();
        let grouped = count > 1
            || a.groups.has_import()
            || a.groups.picks.first().is_some_and(|p| s.fans[p.0].gpu);
        let missing_gpu = a.groups.missing_gpu(s);
        let mixed = |slot| {
            a.groups
                .picks
                .iter()
                .any(|&(i, k)| k == slot && s.fans[i].gpu)
                && a.groups
                    .picks
                    .iter()
                    .any(|&(i, k)| k == slot && !s.fans[i].gpu)
        };
        c.text([104.,147.,827.,26.],
            "Fans on the same curve share a temperature source. Use separate curves for independent control.",
            15.,DIM,false,LEFT);
        c.text([104.,177.,827.,26.],if missing_gpu{
                "GPU temperature is unavailable. Select CPU for the affected curves or reconnect the GPU."
            } else if a.groups.picks.iter().any(|p|mixed(p.1)) {
                "Mixed curves always include their GPU fans. Choose Linked for those GPUs or All for every GPU."
            } else if s.cpu=="-"{
                "Graphics card fans use their own GPU temperature."
            } else if !s.has_gpu_temp(){
                "Only CPU temperature is available for motherboard fans."
            } else {
                "CPU + GPU uses whichever is hotter. The GPU fans can stay under automatic control."
            },14.,if missing_gpu{GOLD}else{DIM},false,LEFT);
        #[cfg(windows)]
        if !a.machine.ready() && !crate::link::legacy() {
            self.button(
                [739., 104., 196., 36.],
                "Enable board sensors",
                SensorSetup,
                EDGE,
            )
        } else if count == 0 && a.startup.can_load_fans() {
            self.button([739., 104., 196., 36.], "Load startup fans", LoadFans, DEEP)
        }
        c.kicker([105., 216., 260., 27.], "FAN", DIM);
        c.kicker([551., 216., 232., 27.], "TEMPERATURE", DIM);
        c.kicker([791., 216., 144., 27.], "CURVE", DIM);
        let start = 5 * a.page;
        for (j, f) in s.fans.iter().enumerate().skip(start).take(5) {
            let y = 253. + (j - start) as f32 * 49.;
            let slot = a.groups.group(j);
            let on = slot.is_some();
            let bg = if a.hover == Fan(j) {
                LIT
            } else if on {
                DEEP
            } else {
                EDGE
            };
            c.cut([105., y, 440., 44.], 10., bg);
            let col = if on {
                MINT
            } else if f.writable() {
                DIM
            } else {
                FAINT
            };
            c.rect([118., y + 13., 18., 18.], 0., col);
            if on {
                c.line(&[[122., y + 22.], [125., y + 25.], [132., y + 18.]], 2., BG)
            } else {
                c.rect([119.5, y + 14.5, 15., 15.], 0., bg)
            }
            c.text(
                [146., y, 286., 44.],
                &f.name,
                14.,
                if f.writable() { FG } else { DIM },
                true,
                LEFT,
            );
            c.text(
                [432., y, 113., 44.],
                &if f.rpm > 0 {
                    format!("{} RPM", f.rpm)
                } else {
                    "—".into()
                },
                14.,
                DIM,
                false,
                CENTER,
            );
            self.zones
                .push(([105., y, if on { 440. } else { 830. }, 44.], Fan(j)));
            if let Some(slot) = slot
                && !f.gpu
                && (s.has_gpu_temp() || a.groups.sources.hotter(slot))
            {
                let both = mixed(slot);
                let hotter = a.groups.sources.hotter(slot);
                self.choice(
                    [551., y, if both { 121. } else { 79. }, 44.],
                    if both { "CPU + linked" } else { "CPU" },
                    Source(j, false),
                    !hotter,
                );
                self.choice(
                    [
                        if both { 677. } else { 635. },
                        y,
                        if both { 108. } else { 150. },
                        44.,
                    ],
                    if both { "CPU + all" } else { "CPU + GPU" },
                    if s.has_gpu_temp() {
                        Source(j, true)
                    } else {
                        Nothing
                    },
                    hotter,
                );
            } else {
                c.cut([551., y, 234., 44.], 10., if on { DEEP } else { PANEL });
                let kind = if !on && !f.writable() {
                    "Read only"
                } else if slot.is_some_and(mixed) {
                    "Shared with CPU"
                } else if f.gpu {
                    "GPU"
                } else if on {
                    "CPU"
                } else {
                    "—"
                };
                c.text(
                    [551., y, 234., 44.],
                    kind,
                    14.,
                    if f.gpu { BLUE } else { DIM },
                    true,
                    CENTER,
                );
            }
            if let Some(slot) = slot
                && grouped
                && f.writable()
            {
                self.button(
                    [791., y, 144., 44.],
                    &format!("Curve {}   ›", slot + 1),
                    GroupMenu(j),
                    MINT,
                );
            } else {
                c.tab([791., y, 144., 44.], if on { DEEP } else { PANEL });
                let label = if on && !f.writable() {
                    "Read only"
                } else if on {
                    CHANNELS[a.profiles.selected]
                } else {
                    "—"
                };
                c.text(
                    [791., y, 144., 44.],
                    label,
                    14.,
                    if on { MINT } else { DIM },
                    true,
                    CENTER,
                );
            }
        }
        let reason = match a.fan.map(|i| &s.fans[i]) {
            Some(f) if !f.writable() => &f.reason,
            Some(f) if a.hub.live.risks.waiting(&f.name) => {
                "High or steady speed. Let the PC idle during preview so RFlow can check again."
            }
            _ if count == 0 && !a.message.is_empty() => &a.message,
            _ if count == crate::worker::MAX_FANS => {
                "Eight fans selected. Clear a checkmark to choose a different fan."
            }
            _ if grouped => {
                "Select a curve number to group fans. Each curve follows its hottest selected input."
            }
            Some(_) => a.guide.device_advice(),
            None => {
                "Previewing a curve won’t change fan speeds. Leave pumps and unfamiliar fans alone."
            }
        };
        c.text([103., 506., 834., 36.], reason, 14., DIM, false, LEFT);
        let pages = s.fans.len().div_ceil(5);
        if pages > 1 {
            self.button(
                [105., 552., 100., 33.],
                "Previous",
                if a.page > 0 {
                    Page(a.page - 1)
                } else {
                    Nothing
                },
                EDGE,
            );
            self.button(
                [213., 552., 84., 33.],
                "Next",
                if a.page + 1 < pages {
                    Page(a.page + 1)
                } else {
                    Nothing
                },
                EDGE,
            );
            c.text(
                [306., 552., 149., 33.],
                &format!("{} of {pages}", a.page + 1),
                14.,
                DIM,
                false,
                LEFT,
            );
        }
        c.text(
            [700., 551., 232., 33.],
            &format!("{count} selected"),
            14.,
            if count > 0 { MINT } else { DIM },
            true,
            RIGHT,
        );
        self.button(
            [733., 608., 202., 38.],
            if count > 1 {
                "Preview fans"
            } else {
                "Preview fan"
            },
            if count > 0 && !missing_gpu {
                Monitor
            } else {
                Nothing
            },
            MINT,
        );
    }
    pub(super) fn confirm_fans(&mut self) {
        let (a, c) = (self.a, self.c);
        let Some(l) = &a.link else { return };
        let shift = (8 - l.targets.len()) as f32 * 19.5;
        let b = [149., 56. + shift, CONFIRM_WIDTH, 642. - 2. * shift];
        self.panel(b);
        self.zones.push((b, Nothing));
        c.head(
            [176., 77. + shift, 660., 41.],
            "ENABLE FAN CONTROL?",
            24.,
            FG,
            LEFT,
        );
        c.text(
            [179., 124. + shift, 668., 30.],
            "Check every fan below. Pumps and unknown connections must stay off this list.",
            15.,
            GOLD,
            false,
            LEFT,
        );
        for (j, t) in l.targets.iter().enumerate() {
            let y = 166. + shift + j as f32 * 39.;
            c.text([179., y, 269., 36.], &t.fan.name, 14., FG, true, LEFT);
            c.text(
                [451., y, 172., 36.],
                l.source(t.group),
                14.,
                DIM,
                false,
                LEFT,
            );
            c.text(
                [620., y, 119., 36.],
                &format!("{} RPM", t.sample.rpm),
                14.,
                DIM,
                false,
                RIGHT,
            );
            c.text(
                [744., y, 107., 36.],
                &format!("Curve {}", t.group + 1),
                14.,
                MINT,
                true,
                RIGHT,
            );
            c.rect([179., y + 37., 673., 1.], 0., LINE);
        }
        for (j,line) in [
            "I verified these fans can run at the lowest curve speed and no other app controls them.",
            "Fans start at full speed and return to full speed at the emergency limit.",
            "Esc restores automatic control for all selected fans. A driver crash may require a reboot.",
        ].iter().enumerate(){
            c.text([179.,483.-shift+j as f32*30.,680.,28.],line,14.,DIM,false,LEFT);
        }
        c.text(
            [179., 581. - shift, 675., 30.],
            if cfg!(windows) {
                "After checking these fans, you can save them for Windows startup."
            } else {
                "Your selection applies to this session."
            },
            14.,
            FG,
            true,
            LEFT,
        );
        self.button([179., 630. - shift, 112., 40.], "Back", Cancel, EDGE);
        self.button(
            [649., 630. - shift, 202., 40.],
            "Confirm & enable",
            if l.can_arm() { Arm } else { Nothing },
            MINT,
        );
    }
}
