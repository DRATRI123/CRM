//! Outgoing email. SMTP in real deployments; a log sink for local
//! development; an in-memory outbox for tests.

use std::sync::{Arc, Mutex, RwLock};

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
    /// Another mailer that can be swapped while the server runs (email set
    /// up from the app takes effect without a restart).
    Switchable(RwLock<Arc<Mailer>>),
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

    pub fn switchable(inner: Mailer) -> Self {
        Mailer::Switchable(RwLock::new(Arc::new(inner)))
    }

    /// Use `next` from now on. Only a switchable mailer changes; returns whether it did.
    pub fn replace(&self, next: Mailer) -> bool {
        match self {
            Mailer::Switchable(slot) => {
                *slot.write().expect("mailer lock") = Arc::new(next);
                true
            }
            _ => false,
        }
    }

    /// Connect and sign in to the mail server without sending anything.
    pub async fn check_login(&self) -> anyhow::Result<()> {
        match self {
            Mailer::Smtp { transport, .. } => {
                if !transport.test_connection().await? {
                    anyhow::bail!("the mail server closed the connection");
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub async fn send(&self, mail: OutgoingMail) -> anyhow::Result<()> {
        match self {
            Mailer::Switchable(slot) => {
                let inner = slot.read().expect("mailer lock").clone();
                Box::pin(inner.send(mail)).await?;
            }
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
