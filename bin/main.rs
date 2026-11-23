//! Punto de entrada de la UI (iced). La lógica vive en la librería `freereels`.

use iced::widget::{button, column, text, text_input, Column};
use iced::Center;

fn main() -> iced::Result {
    iced::run(App::update, App::view)
}

#[derive(Default)]
struct App {
    url: String,
    status: String,
}

#[derive(Debug, Clone)]
enum Message {
    UrlChanged(String),
    Start,
}

impl App {
    fn update(&mut self, message: Message) {
        match message {
            Message::UrlChanged(value) => self.url = value,
            Message::Start => {
                self.status = if self.url.trim().is_empty() {
                    "Ingresá una URL o elegí un archivo primero.".to_string()
                } else {
                    format!("Recibido: {} (pipeline próximamente)", self.url)
                };
            }
        }
    }

    fn view(&self) -> Column<'_, Message> {
        column![
            text("FreeReels").size(28),
            text("Convertí videos largos en clips verticales").size(14),
            text_input("URL de YouTube o archivo…", &self.url).on_input(Message::UrlChanged),
            button("Generar clips").on_press(Message::Start),
            text(self.status.as_str()).size(12),
        ]
        .spacing(12)
        .align_x(Center)
        .padding(20)
    }
}
