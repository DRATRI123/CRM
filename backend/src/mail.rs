//! Outgoing email. SMTP in real deployments; a log sink for local
//! development; an in-memory outbox for tests.

use std::sync::{Arc, Mutex};

use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor, message::header::ContentType};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingMail {
    pub to: String,
    pub subject: String,
    pub body: String,
}

pub enum Mailer {
    Smtp {
        transport: AsyncSmtpTransport<Tokio1Executor>,
        from: String,
    },
    /// Development only: writes the message to the log.
    Log,
    /// Tests: collects messages.
    Memory(Arc<Mutex<Vec<OutgoingMail>>>),
}

impl Mailer {
    pub fn from_config(smtp_url: Option<&str>, from: &str) -> anyhow::Result<Self> {
        match smtp_url {
            Some(url) => Ok(Mailer::Smtp {
                transport: AsyncSmtpTransport::<Tokio1Executor>::from_url(url)?.build(),
                from: from.to_owned(),
            }),
            None => Ok(Mailer::Log),
        }
    }

    pub async fn send(&self, mail: OutgoingMail) -> anyhow::Result<()> {
        match self {
            Mailer::Smtp { transport, from } => {
                let msg = Message::builder()
                    .from(from.parse()?)
                    .to(mail.to.parse()?)
                    .subject(mail.subject)
                    .header(ContentType::TEXT_PLAIN)
                    .body(mail.body)?;
                transport.send(msg).await?;
            }
            Mailer::Log => {
                tracing::warn!(to = %mail.to, subject = %mail.subject, body = %mail.body,
                    "SMTP_URL not configured: email written to log instead of sent");
            }
            Mailer::Memory(outbox) => outbox.lock().expect("outbox mutex").push(mail),
        }
        Ok(())
    }
}
