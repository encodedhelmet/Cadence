// SPDX-License-Identifier: GPL-3.0-only

mod app;
mod config;
mod i18n;
mod message;
mod model;
mod player;
mod ui;

fn main() -> cosmic::iced::Result {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    i18n::init(&i18n_embed::DesktopLanguageRequester::requested_languages());

    let settings = cosmic::app::Settings::default().size_limits(
        cosmic::iced::Limits::NONE
            .min_width(360.0)
            .min_height(320.0),
    );
    cosmic::app::run::<app::App>(settings, ())
}
