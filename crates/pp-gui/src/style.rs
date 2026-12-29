//! Stile del launcher: sfondo a tutta finestra, barra inferiore sfumata,
//! pulsante Gioca grande. Grafica originale, solo CSS.

pub const CSS: &str = r#"
@define-color accent_bg_color #e6aa38;
@define-color accent_fg_color #241500;
@define-color accent_color #ffd470;

@define-color pp_night #090f20;
@define-color pp_night_deep #060a16;
@define-color pp_gold #ffd36e;
@define-color pp_gold_deep #f2a227;
@define-color pp_gold_light #ffe8a3;
@define-color pp_gold_ink #2c1900;

window.background {
    background-color: @pp_night;
}

.pp-bg {
    background: radial-gradient(circle at 70% 28%, #2e5585 0%, #172748 44%, #090f20 100%);
}

.pp-header {
    background: linear-gradient(
        to bottom,
        alpha(@pp_night_deep, 0.56) 0%,
        alpha(@pp_night_deep, 0.30) 40%,
        alpha(@pp_night_deep, 0.08) 75%,
        transparent 100%
    );
    border: none;
    box-shadow: none;
}

.pp-round,
.pp-menu > button {
    padding: 0;
    border-radius: 999px;
    background-color: alpha(@pp_night, 0.64);
    border: 1px solid alpha(white, 0.16);
    color: alpha(white, 0.92);
    box-shadow: 0 4px 14px alpha(black, 0.35), inset 0 1px 0 alpha(white, 0.12);
    transition: background-color 160ms ease, border-color 160ms ease, color 160ms ease, box-shadow 160ms ease;
}

.pp-round {
    min-width: 44px;
    min-height: 44px;
}

.pp-menu {
    background: none;
    box-shadow: none;
    padding: 0;
}

.pp-menu > button {
    min-width: 36px;
    min-height: 36px;
}

.pp-round:hover,
.pp-menu > button:hover {
    background-color: alpha(#152242, 0.80);
    border-color: alpha(@pp_gold, 0.50);
    color: @pp_gold_light;
    box-shadow: 0 4px 16px alpha(black, 0.42), 0 0 12px alpha(@pp_gold, 0.18), inset 0 1px 0 alpha(white, 0.18);
}

.pp-round:active,
.pp-menu > button:checked,
.pp-menu > button:active {
    background-color: alpha(@pp_night_deep, 0.88);
    border-color: alpha(@pp_gold, 0.75);
    color: @pp_gold;
    box-shadow: 0 2px 8px alpha(black, 0.45), inset 0 1px 3px alpha(black, 0.35);
}

.pp-round:disabled,
.pp-menu > button:disabled {
    background-color: alpha(@pp_night, 0.38);
    border-color: alpha(white, 0.08);
    color: alpha(white, 0.40);
    box-shadow: none;
}

.pp-menu popover > contents {
    background-color: alpha(#0c1428, 0.95);
    border: 1px solid alpha(@pp_gold, 0.18);
    border-radius: 14px;
    padding: 6px;
    box-shadow: 0 12px 32px alpha(black, 0.55), inset 0 1px 0 alpha(white, 0.08);
}

.pp-menu popover separator {
    background-color: alpha(white, 0.10);
    margin: 4px 6px;
}

.pp-bottom {
    padding: 36px 28px 26px 28px;
    background: linear-gradient(
        to top,
        alpha(@pp_night_deep, 0.88) 0%,
        alpha(@pp_night_deep, 0.72) 24%,
        alpha(@pp_night_deep, 0.46) 50%,
        alpha(@pp_night_deep, 0.22) 72%,
        alpha(@pp_night_deep, 0.06) 88%,
        transparent 100%
    );
}

.pp-title {
    font-size: 30pt;
    font-weight: 900;
    color: white;
    text-shadow: 0 2px 10px alpha(black, 0.65);
}

.pp-sub {
    color: alpha(white, 0.92);
    font-size: 10pt;
    font-weight: 600;
    text-shadow: 0 1px 5px alpha(black, 0.85);
}

.pp-status {
    color: alpha(#f5f8ff, 0.95);
    font-size: 10pt;
    font-weight: 600;
    text-shadow: 0 1px 6px alpha(black, 0.90);
}

.pp-badge {
    padding: 3px 12px;
    border-radius: 999px;
    font-size: 9pt;
    font-weight: 700;
    color: alpha(white, 0.92);
    background-color: alpha(@pp_night, 0.68);
    border: 1px solid alpha(white, 0.16);
    box-shadow: 0 2px 8px alpha(black, 0.28), inset 0 1px 0 alpha(white, 0.08);
}

.pp-badge-accent {
    background-color: alpha(#ffb347, 0.24);
    border-color: alpha(@pp_gold, 0.45);
    color: @pp_gold_light;
}

.pp-play {
    min-width: 204px;
    min-height: 58px;
    border-radius: 29px;
    font-size: 16.5pt;
    font-weight: 900;
    letter-spacing: 0.8px;
    background-color: transparent;
    background-image: linear-gradient(to bottom, #ffe08a 0%, #ffc852 52%, #f4a428 100%);
    color: @pp_gold_ink;
    text-shadow: 0 1px 0 alpha(white, 0.35);
    border: 1px solid alpha(#fff4cc, 0.55);
    box-shadow: 0 6px 20px alpha(#f4a428, 0.40), 0 2px 6px alpha(black, 0.35), inset 0 1px 0 alpha(white, 0.55);
    transition: box-shadow 160ms ease, border-color 160ms ease, color 160ms ease, background-image 160ms ease;
}

.pp-play:hover {
    background-image: linear-gradient(to bottom, #ffebaa 0%, #ffd56e 52%, #ffb23b 100%);
    border-color: alpha(#fff8dc, 0.78);
    box-shadow: 0 8px 26px alpha(#ffc44d, 0.55), 0 2px 8px alpha(black, 0.35), inset 0 1px 0 alpha(white, 0.72);
}

.pp-play:active {
    background-image: linear-gradient(to bottom, #f0ab34 0%, #e4971e 100%);
    border-color: alpha(@pp_gold, 0.50);
    box-shadow: 0 2px 8px alpha(black, 0.45), inset 0 2px 5px alpha(#5c3400, 0.35);
}

.pp-play:disabled {
    background-image: linear-gradient(to bottom, alpha(#d9b466, 0.36), alpha(#b88832, 0.36));
    border-color: alpha(@pp_gold, 0.22);
    color: alpha(#fff3d6, 0.65);
    text-shadow: none;
    box-shadow: none;
}

.pp-progress trough {
    min-height: 8px;
    border-radius: 999px;
    background-color: alpha(@pp_night, 0.72);
    border: 1px solid alpha(white, 0.14);
    box-shadow: inset 0 1px 3px alpha(black, 0.45);
}

.pp-progress progress {
    min-height: 8px;
    border-radius: 999px;
    background-image: linear-gradient(to right, @pp_gold_deep 0%, @pp_gold 65%, @pp_gold_light 100%);
    box-shadow: 0 0 10px alpha(#ffc85a, 0.55);
}

.pp-card {
    padding: 14px 12px 10px 12px;
    border-radius: 18px;
    background-image: linear-gradient(to bottom, alpha(#101a34, 0.78) 0%, alpha(#080e1f, 0.84) 100%);
    border: 1px solid alpha(white, 0.14);
    box-shadow: 0 10px 28px alpha(black, 0.45), inset 0 1px 0 alpha(white, 0.10);
}

.pp-card-title {
    font-size: 11.5pt;
    font-weight: 800;
    letter-spacing: 0.4px;
    color: alpha(white, 0.96);
    text-shadow: 0 1px 4px alpha(black, 0.50);
    margin: 0 8px 6px 8px;
}

.pp-news-row {
    padding: 6px 8px;
    border-radius: 10px;
    color: alpha(white, 0.92);
    transition: background-color 140ms ease, color 140ms ease;
}

.pp-news-row:hover {
    background-color: alpha(white, 0.10);
    color: white;
}

.pp-news-row:active {
    background-color: alpha(@pp_gold, 0.16);
}

.pp-news-kind {
    font-size: 8pt;
    font-weight: 800;
    letter-spacing: 0.2px;
    padding: 2px 9px;
    border-radius: 999px;
    color: @pp_gold_ink;
    background-image: linear-gradient(to bottom, #ffdd82, #f5b642);
    border: 1px solid alpha(#fff3c4, 0.35);
    box-shadow: 0 1px 4px alpha(black, 0.25);
}

.pp-news-date {
    font-size: 9pt;
    font-weight: 500;
    color: alpha(#d8e3f8, 0.72);
}

.pp-menu-item {
    padding: 7px 14px;
    border-radius: 9px;
    font-weight: 500;
    color: alpha(white, 0.92);
    transition: background-color 140ms ease, color 140ms ease;
}

.pp-menu-item:hover {
    background-color: alpha(@pp_gold, 0.14);
    color: @pp_gold_light;
}

.pp-menu-item:active {
    background-color: alpha(@pp_gold, 0.24);
    color: @pp_gold;
}

.pp-menu-item label {
    margin-right: 24px;
}
"#;
