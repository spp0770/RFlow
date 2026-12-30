//! Editor status and actions stay anchored below the plot and settings.
use super::*;

impl View<'_> {
    pub(super) fn controls(&mut self) {
        let (a, c) = (self.a, self.c);
        #[cfg(windows)]
        let sync = a.startup.needs_sync(a);
        #[cfg(target_os = "linux")]
        let sync = false;
        let gpu = a.link.as_ref().map(|l| l.gpu_status()).unwrap_or_default();
        let handed_off = a.link.as_ref().is_some_and(|l| l.handed_off());
        let msg = if !a.active() && gpu != crate::worker::GpuStatus::Ready {
            "Waiting for GPU temperature. Control will stay off until readings recover."
        } else if gpu == crate::worker::GpuStatus::HotMissing {
            "A hot GPU stopped reporting. Emergency cooling stays on until it reports a lower temperature."
        } else if handed_off
            && a.link.as_ref().is_some_and(|l| {
                l.targets
                    .iter()
                    .any(|t| t.sample.driver_auto && t.sample.raw >= f32::from(rflow::FALLBACK))
            })
        {
            "GPU is hot after a 0 RPM reading. NVIDIA has control. Check GPU cooling now."
        } else if a.active() && a.latest.is_some_and(|r| r.guard) {
            "Emergency cooling is active. The curve will resume when temperatures fall."
        } else if gpu == crate::worker::GpuStatus::CpuOnly {
            "GPU temperature unavailable. Using CPU temperature until the GPU reports again."
        } else if gpu == crate::worker::GpuStatus::Partial {
            "One or more GPU readings are missing. Using the hottest available CPU or GPU reading."
        } else if handed_off {
            "GPU fan reported 0 RPM twice. NVIDIA now controls that card’s fans for this session."
        } else if a.link.as_ref().is_some_and(|l| {
            l.targets
                .iter()
                .any(|t| t.sample.cal.stage == crate::worker::calibration::Stage::Revoked)
        }) {
            "Fan speed changed. RFlow restored the original minimum. Check your fans before calibrating again."
        } else if !a.message.is_empty() {
            &a.message
        } else if sync {
            "Save to use the curves shown here both now and at Windows sign-in."
        } else if a.active() && a.dirty() {
            "Changes are live. Save to keep them or choose Revert to undo all edits."
        } else if a.active() {
            if a.link
                .as_ref()
                .is_some_and(|l| l.targets.iter().any(|t| t.waiting))
            {
                "Idle GPU fans stay automatic until they spin up. Esc restores all fans."
            } else {
                "Press Esc to restore automatic control for all selected fans."
            }
        } else if let Some(l) = &a.link {
            if let Some(reason) = l.reason() {
                reason
            } else if l.speed_hold() {
                "High or steady speed. Let the PC idle while RFlow checks again. Leave unknown connections alone."
            } else if l.automatic {
                "Checking saved fans. Leave the PC idle for about a minute while temperatures and speeds settle."
            } else if l.grouped() {
                "Preview only. Save curves to remember assignments. Check every fan before enabling control."
            } else {
                "Monitoring only. Check that you’ve selected the right fan before enabling control."
            }
        } else if let Some(reason) = &a.last_fault {
            reason.as_str()
        } else if a.dirty() {
            "You have unsaved changes."
        } else {
            "Choose Enable Control to review your fans before changing their speeds."
        };
        let layout = a.layout;
        let y = layout.height - if layout.stacked { 168. } else { 111. };
        let (first, rest) = if layout.stacked {
            split_line(msg, ((layout.width - 81.) / 8.) as usize)
        } else {
            (msg, "")
        };
        let line_height = if rest.is_empty() { 36. } else { 22. };
        c.pointer(
            [32., y + (line_height - 14.) * 0.5],
            14.,
            if handed_off || a.last_fault.is_some() || gpu != crate::worker::GpuStatus::Ready {
                GOLD
            } else {
                MINT
            },
        );
        c.text(
            [49., y, layout.width - 81., line_height],
            first,
            14.,
            DIM,
            false,
            LEFT,
        );
        if !rest.is_empty() {
            c.text(
                [49., y + 21., layout.width - 81., 22.],
                rest,
                14.,
                DIM,
                false,
                LEFT,
            );
        }
        c.rect(
            [
                32.,
                y + if layout.stacked { 46. } else { 34. },
                layout.width - 64.,
                2.,
            ],
            0.,
            DIM,
        );
        let dx = layout.width - WIDTH;
        let bottom = layout.height - 64.;
        #[cfg(windows)]
        {
            let row = if layout.stacked { bottom - 48. } else { bottom };
            let (checked, enabled, title) = a.startup.checkbox(a);
            let waiting = a.startup.guard.is_some() && !a.active();
            if a.startup.previous_curve(a).is_some() && !a.updates.installing() {
                self.button(
                    [dx + 489., bottom, 202., 43.],
                    "Load startup curve",
                    LoadStartup,
                    EDGE,
                );
            }
            let b = [32., row + 1., 450., 42.];
            if enabled && a.hover == Startup {
                c.cut(b, 8., PANEL);
            }
            if enabled || checked {
                c.rect(
                    [32., row + 13., 18., 18.],
                    0.,
                    if checked { MINT } else { FAINT },
                );
                if checked {
                    c.line(
                        &[[36., row + 22.], [40., row + 26.], [47., row + 18.]],
                        2.,
                        BG,
                    );
                } else {
                    c.rect([33.5, row + 14.5, 15., 15.], 0., BG);
                }
            }
            c.text(
                [
                    if checked || enabled { 60. } else { 30. },
                    row + 1.,
                    419.,
                    42.,
                ],
                &title,
                14.,
                if checked { MINT } else { DIM },
                true,
                LEFT,
            );
            if waiting {
                self.button(
                    [dx + 821., bottom, 187., 43.],
                    "Cancel startup",
                    Disconnect,
                    EDGE,
                );
                return;
            }
            if enabled {
                self.zones.push((b, Startup));
            }
        }
        if let Some(l) = &a.link {
            if a.candidates() != 0 {
                self.button(
                    [dx + 509., bottom, 164., 43.],
                    "Calibrate fans",
                    Calibrate,
                    DEEP,
                );
            }
            if l.armed && a.can_edit() && (a.dirty() || sync) {
                if a.dirty() {
                    self.button([dx + 685., bottom, 122., 43.], "Revert", Revert, EDGE);
                }
                self.button(
                    [dx + 821., bottom, 187., 43.],
                    if l.grouped() {
                        "Save curves"
                    } else {
                        "Save profile"
                    },
                    Save,
                    MINT,
                );
            } else if !l.armed {
                if l.grouped() && a.groups.dirty() {
                    self.button([dx + 534., bottom, 122., 43.], "Revert", Revert, EDGE);
                }
                self.button(
                    [dx + 666., bottom, 146., 43.],
                    if l.grouped() {
                        "Save curves"
                    } else {
                        "Save profile"
                    },
                    Save,
                    EDGE,
                );
                self.button(
                    [dx + 826., bottom, 182., 43.],
                    if l.writable() && !l.can_arm() {
                        "Checking speeds…"
                    } else if l.writable() {
                        "Review & enable"
                    } else {
                        "Monitor only"
                    },
                    if l.can_arm() { Confirm } else { Nothing },
                    MINT,
                );
            }
        } else {
            self.button(
                [dx + 705., bottom, 123., 43.],
                "Revert",
                if a.dirty() { Revert } else { Nothing },
                EDGE,
            );
            self.button(
                [dx + 841., bottom, 167., 43.],
                "Save profile",
                Save,
                if a.dirty() { MINT } else { EDGE },
            );
        }
    }
}
