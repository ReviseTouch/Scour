//! The desktop's palette, given to the phone's window: the same schemes,
//! field for field, chosen by the system's light or dark.

use crate::{Phone, Scheme, Theme};
use slint::ComponentHandle;

pub(crate) fn fill(window: &Phone) {
    let theme = window.global::<Theme>();
    theme.set_light_scheme(scheme(&scour_ui::LIGHT));
    theme.set_dark_scheme(scheme(&scour_ui::DARK));
    if let Ok(chosen) = std::env::var("SCOUR_PHONE_SCHEME") {
        theme.set_chosen(chosen.into());
    }
}

fn scheme(p: &scour_ui::Palette) -> Scheme {
    let c = |x: &scour_ui::Rgba| {
        let (a, r, g, b) = x.argb();
        slint::Brush::SolidColor(slint::Color::from_argb_u8(a, r, g, b))
    };
    Scheme {
        ground: c(&p.ground),
        panel: c(&p.panel),
        panel_2: c(&p.panel_2),
        line: c(&p.line),
        line_soft: c(&p.line_soft),
        ink: c(&p.ink),
        ink_2: c(&p.ink_2),
        ink_3: c(&p.ink_3),
        mark: c(&p.mark),
        mark_ink: c(&p.mark_ink),
        pick: c(&p.pick),
        focus: c(&p.focus),
        hover: c(&p.hover),
        danger: c(&p.danger),
        t0: c(&p.t[0]),
        t1: c(&p.t[1]),
        t2: c(&p.t[2]),
        t3: c(&p.t[3]),
        t4: c(&p.t[4]),
        t5: c(&p.t[5]),
        k0: c(&p.k[0]),
        k1: c(&p.k[1]),
        k2: c(&p.k[2]),
        k3: c(&p.k[3]),
        k4: c(&p.k[4]),
        k5: c(&p.k[5]),
        kx: c(&p.kx),
        q_term: c(&p.q_term),
        q_key: c(&p.q_key),
        q_val: c(&p.q_val),
        q_glob: c(&p.q_glob),
        q_not: c(&p.q_not),
        q_bad: c(&p.q_bad),
        cap: c(&p.cap),
        cap_ring: c(&p.cap_ring),
        cap_read: c(&p.cap_read),
        cap_read_ring: c(&p.cap_read_ring),
        cap_neg: c(&p.cap_neg),
        cap_neg_ring: c(&p.cap_neg_ring),
        disk_system: c(&p.disk_system),
        disk_fixed: c(&p.disk_fixed),
        disk_removable: c(&p.disk_removable),
        disk_network: c(&p.disk_network),
        disk_optical: c(&p.disk_optical),
    }
}
