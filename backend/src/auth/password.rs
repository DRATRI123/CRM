//! Argon2id password hashing and password policy.

use std::sync::LazyLock;

use argon2::{
    Algorithm, Argon2, Params, PasswordHash, PasswordHasher, PasswordVerifier, Version,
    password_hash::{SaltString, rand_core::OsRng},
};

/// OWASP-recommended Argon2id parameters (19 MiB, 2 iterations, 1 lane).
fn argon2() -> Argon2<'static> {
    Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::new(19 * 1024, 2, 1, None).expect("valid params"))
}

pub fn hash(password: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    argon2().hash_password(password.as_bytes(), &salt).expect("argon2 hashing").to_string()
}

pub fn verify(password: &str, phc: &str) -> bool {
    PasswordHash::new(phc).is_ok_and(|h| argon2().verify_password(password.as_bytes(), &h).is_ok())
}

/// A real hash of a random value, verified when the account does not exist so
/// response timing does not reveal which emails are registered.
static DUMMY_HASH: LazyLock<String> = LazyLock::new(|| hash(&crate::crypto::random_token(16)));

pub fn verify_dummy(password: &str) {
    let _ = verify(password, &DUMMY_HASH);
}

const COMMON: &[&str] = &[
    "password",
    "password1",
    "password123",
    "1234567890",
    "12345678910",
    "qwertyuiop",
    "iloveyou12",
    "welcome123",
    "admin12345",
    "letmein123",
    "abc1234567",
    "passw0rd123",
    "qwerty12345",
];

/// Returns a user-facing reason when the password is unacceptable.
pub fn policy_violation(password: &str, email: &str) -> Option<&'static str> {
    let len = password.chars().count();
    if len < 10 {
        return Some("must be at least 10 characters");
    }
    if len > 128 {
        return Some("must be at most 128 characters");
    }
    let lower = password.to_lowercase();
    if COMMON.contains(&lower.as_str()) {
        return Some("is too common");
    }
    let local = email.split('@').next().unwrap_or_default().to_lowercase();
    if local.len() >= 4 && lower.contains(&local) {
        return Some("must not contain your email address");
    }
    let classes = [
        password.chars().any(|c| c.is_lowercase()),
        password.chars().any(|c| c.is_uppercase()),
        password.chars().any(|c| c.is_ascii_digit()),
        password.chars().any(|c| !c.is_alphanumeric()),
    ]
    .iter()
    .filter(|b| **b)
    .count();
    if classes < 2 && len < 16 {
        return Some("must mix letters with numbers or symbols (or be 16+ characters)");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_and_verify() {
        let h = hash("Correct horse 9");
        assert!(h.starts_with("$argon2id$"));
        assert!(verify("Correct horse 9", &h));
        assert!(!verify("correct horse 9", &h));
        assert!(!verify("x", "not-a-phc-string"));
    }

    #[test]
    fn policy() {
        assert!(policy_violation("short1!", "a@b.c").is_some());
        assert!(policy_violation("password123", "a@b.c").is_some());
        assert!(policy_violation("priyapatel99!", "priyapatel@x.in").is_some());
        assert!(policy_violation("alllowercaseletters", "a@b.c").is_none(), "long passphrases are fine");
        assert!(policy_violation("onlyletters", "a@b.c").is_some());
        assert!(policy_violation("Saffron-Ledger-24", "a@b.c").is_none());
    }
}
