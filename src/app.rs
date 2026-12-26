// SPDX-License-Identifier: GPL-3.0-only

use crate::message::Message;
use crate::model::State;
use crate::{fl, ui};
use cosmic::app::{Core, Task, context_drawer::ContextDrawer};
use cosmic::widget::{self, about::About, nav_bar};
use cosmic::{Application, Element};

pub const APP_ID: &str = "com.github.encodedhelmet.Cadence";
const APP_ICON: &[u8] = include_bytes!("../resources/icons/hicolor/scalable/apps/icon.svg");

pub struct App {
    core: Core,
    about: About,
    nav: nav_bar::Model,
    state: State,
}

impl Application for App {
    type Executor = cosmic::executor::Default;
    type Flags = ();
    type Message = Message;
    const APP_ID: &'static str = APP_ID;

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, (): Self::Flags) -> (Self, Task<Message>) {
        let about = About::default()
            .name(fl!("app-title"))
            .icon(widget::icon::from_svg_bytes(APP_ICON))
            .version(env!("CARGO_PKG_VERSION"))
            .links([(fl!("repository"), env!("CARGO_PKG_REPOSITORY"))])
            .license(env!("CARGO_PKG_LICENSE"));
        let app = Self {
            core,
            about,
            nav: nav_bar::Model::default(),
            state: State::default(),
        };
        (app, Task::none())
    }

    fn nav_model(&self) -> Option<&nav_bar::Model> {
        Some(&self.nav)
    }

    fn header_start(&self) -> Vec<Element<'_, Message>> {
        ui::header_start(&self.state)
    }

    fn header_end(&self) -> Vec<Element<'_, Message>> {
        ui::header_end(&self.state)
    }

    fn view(&self) -> Element<'_, Message> {
        ui::content(&self.state)
    }

    fn footer(&self) -> Option<Element<'_, Message>> {
        ui::footer(&self.state)
    }

    fn dialog(&self) -> Option<Element<'_, Message>> {
        ui::dialog(&self.state)
    }

    fn context_drawer(&self) -> ContextDrawer<'_, Message> {
        ui::context_drawer(&self.state, &self.about)
    }

    fn update(&mut self, _message: Message) -> Task<Message> {
        Task::none()
    }
}
