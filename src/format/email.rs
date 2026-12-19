use super::{
    FormatError::{self, ArchiveLimitExceeded, EncryptedDocument, UnsupportedContent},
    limits::ExtractBudget,
    package::Markdown,
};
use mail_parser::{Message, MessageParser, MimeHeaders, PartType};

// Plain text can itself contain image markup that a Markdown viewer would load.
fn without_images(text: &str) -> std::borrow::Cow<'_, str> {
    static IMAGES: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)<(?:img|image|source)\b[^>]*>|!\[[^\]\n]*\](?:\([^)]*\)|\[[^\]\n]*\])?",
        )
        .unwrap()
    });
    IMAGES.replace_all(text, "")
}

fn validate(message: &Message<'_>, remaining: &mut usize) -> Result<(), FormatError> {
    *remaining = remaining
        .checked_sub(message.parts.len())
        .ok_or(ArchiveLimitExceeded)?;
    for part in &message.parts {
        if part.is_content_type("multipart", "encrypted")
            || part.is_content_type("application", "pkcs7-mime")
            || part.is_content_type("application", "x-pkcs7-mime")
            || part.is_content_type("application", "pgp-encrypted")
        {
            return Err(EncryptedDocument);
        }
        match &part.body {
            PartType::Message(nested) => validate(nested, remaining)?,
            PartType::Text(s) | PartType::Html(s) if s.contains("-----BEGIN PGP MESSAGE-----") => {
                return Err(EncryptedDocument);
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn extract(bytes: &[u8]) -> Result<String, FormatError> {
    let mut budget = ExtractBudget::default();
    let message = MessageParser::default()
        .parse(bytes)
        .ok_or(UnsupportedContent)?;
    validate(&message, &mut budget.max_mime_parts)?;
    let mut output = Markdown::new(budget.max_extracted_utf8_bytes);
    output.push("# Email\n\n")?;
    if let Some(subject) = message.subject() {
        output.push("Subject: ")?;
        output.push(&without_images(subject).replace(['\r', '\n'], " "))?;
        output.push("\n")?;
    }
    for (label, addresses) in [
        ("From", message.from()),
        ("To", message.to()),
        ("Cc", message.cc()),
    ] {
        if let Some(addresses) = addresses {
            output.push(label)?;
            output.push(": ")?;
            for (index, addr) in addresses.iter().enumerate() {
                if index > 0 {
                    output.push(", ")?;
                }
                if let Some(name) = addr.name() {
                    output.push(&without_images(name).replace(['\r', '\n'], " "))?;
                }
                if let Some(address) = addr.address() {
                    if addr.name().is_some() {
                        output.push(" <")?;
                    }
                    output.push(&without_images(address))?;
                    if addr.name().is_some() {
                        output.push(">")?;
                    }
                }
            }
            output.push("\n")?;
        }
    }
    if let Some(date) = message.date() {
        output.push(&format!("Date: {}\n", date.to_rfc822()))?;
    }
    output.push("\n")?;

    // The parser indexes parents before children. Exclude entire attached subtrees,
    // even when their plain text descendants have no disposition of their own.
    let mut excluded = vec![false; message.parts.len()];
    for (id, part) in message.parts.iter().enumerate() {
        if excluded[id]
            || part.attachment_name().is_some()
            || part.content_disposition().is_some_and(|d| !d.is_inline())
        {
            if let PartType::Multipart(children) = &part.body {
                for &child in children {
                    excluded[child as usize] = true;
                }
            }
            continue;
        }
        if let PartType::Text(body) = &part.body
            && message.text_body.contains(&(id as u32))
            && (part.content_type().is_none() || part.is_content_type("text", "plain"))
        {
            if part.is_encoding_problem {
                return Err(FormatError::InvalidEncoding);
            }
            output.paragraph(
                &without_images(body)
                    .replace("\r\n", "\n")
                    .replace('\r', "\n"),
            )?;
        }
    }
    if !output.visible {
        return Err(UnsupportedContent);
    }
    Ok(output.text.trim_end().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoded_headers_and_only_plain_bodies() {
        let mail = concat!(
            "From: =?UTF-8?B?7ZmN6ri464+Z?= <user@example.com>\r\n",
            "To: =?UTF-8?Q?Alice_Smith?= <a@example.com>\r\n",
            "Cc: b@example.com\r\nDate: Tue, 1 Jul 2003 10:52:37 +0200\r\n",
            "Subject: =?UTF-8?B?7ZmN6ri464+Z?=\r\n",
            "Received: CANARY\r\nMessage-ID: <CANARY@example.org>\r\nDKIM-Signature: CANARY\r\n",
            "Authentication-Results: CANARY\r\nReturn-Path: <CANARY@example.com>\r\nX-Route: CANARY\r\n",
            "Content-Type: multipart/mixed; boundary=x\r\n\r\n",
            "--x\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n",
            "=ED=99=8D=EA=B8=B8=EB=8F=99 user=40example.com\r\n",
            "--x\r\nContent-Type: text/html\r\n\r\n<img src='https://CANARY'>\r\n",
            "--x\r\nContent-Type: text/plain\r\nContent-Transfer-Encoding: base64\r\n\r\n",
            "7ZmN6ri464+ZIHVzZXJAZXhhbXBsZS5jb20=\r\n",
            "--x\r\nContent-Type: text/plain\r\nContent-Disposition: attachment\r\n\r\nCANARY\r\n",
            "--x\r\nContent-Type: multipart/alternative; boundary=y\r\nContent-Disposition: attachment\r\n\r\n",
            "--y\r\nContent-Type: text/plain\r\n\r\nCANARY\r\n--y--\r\n--x--\r\n"
        );
        let text = extract(mail.as_bytes()).unwrap();
        assert!(text.starts_with("# Email\n\nSubject: 홍길동\nFrom: 홍길동 <user@example.com>\nTo: Alice Smith <a@example.com>\nCc: b@example.com\nDate: "));
        assert!(text.ends_with("\n\n홍길동 user@example.com\n\n홍길동 user@example.com"));
        assert!(!text.contains("CANARY"));
    }

    #[test]
    fn plain_text_image_markup_is_excluded() {
        let mail = b"Subject: Test <img src='https://CANARY'>\r\n\r\nBody ![pixel](https://CANARY)";
        assert_eq!(
            extract(mail).unwrap().trim(),
            "# Email\n\nSubject: Test \n\nBody"
        );
    }

    #[test]
    fn rejects_unsupported_and_encrypted() {
        for content in ["text/html\r\n\r\n<p>html</p>", "text/plain\r\n\r\n  "] {
            assert_eq!(
                extract(format!("Subject: Hello\r\nContent-Type: {content}").as_bytes()),
                Err(UnsupportedContent)
            );
        }
        for content in [
            "multipart/encrypted; boundary=x",
            "application/pkcs7-mime",
            "application/pgp-encrypted",
            "text/plain\r\n\r\n-----BEGIN PGP MESSAGE-----",
        ] {
            assert_eq!(
                extract(format!("Content-Type: {content}\r\n\r\ndata").as_bytes()),
                Err(EncryptedDocument)
            );
        }
    }

    #[test]
    fn enforces_part_and_output_limits() {
        let parts = "--x\r\nContent-Type: text/plain\r\n\r\nabc\r\n".repeat(129);
        let mail = format!("Content-Type: multipart/mixed; boundary=x\r\n\r\n{parts}--x--\r\n");
        assert_eq!(extract(mail.as_bytes()), Err(ArchiveLimitExceeded));
        let mail = format!("Subject: huge\r\n\r\n{}", "a".repeat(8 * 1024 * 1024));
        assert_eq!(extract(mail.as_bytes()), Err(ArchiveLimitExceeded));
    }
}
