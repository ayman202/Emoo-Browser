#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputKind {
    Text,
    Email,
    Password,
    Number,
    Checkbox,
}

#[derive(Debug, Clone)]
pub struct FormField {
    pub name: String,
    pub kind: InputKind,
    pub value: String,
    pub required: bool,
    pub min_length: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    pub field: String,
    pub message: String,
}

pub fn validate_form(fields: &[FormField]) -> Vec<FieldError> {
    let mut errors = Vec::new();
    for f in fields {
        let trimmed = f.value.trim();
        if f.required && trimmed.is_empty() {
            errors.push(FieldError {
                field: f.name.clone(),
                message: "هذا الحقل مطلوب".to_owned(),
            });
            continue;
        }
        if !trimmed.is_empty() && f.min_length > 0 && trimmed.chars().count() < f.min_length {
            errors.push(FieldError {
                field: f.name.clone(),
                message: format!("الحد الأدنى للطول {} أحرف", f.min_length),
            });
        }
        if f.kind == InputKind::Email && !trimmed.is_empty() {
            let valid = trimmed.contains('@') && trimmed.split('@').nth(1).is_some_and(|d| d.contains('.'));
            if !valid {
                errors.push(FieldError {
                    field: f.name.clone(),
                    message: "بريد إلكتروني غير صالح".to_owned(),
                });
            }
        }
    }
    errors
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// ترميز النموذج بصيغة application/x-www-form-urlencoded الآمنة
pub fn encode_urlencoded(fields: &[FormField]) -> String {
    fields
        .iter()
        .map(|f| format!("{}={}", percent_encode(&f.name), percent_encode(&f.value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// ضمان عدم تعبئة كلمة المرور تلقائياً إلا على نفس الأصل (Origin) بالضبط
pub fn allow_password_autofill(saved_origin: &str, current_origin: &str, is_https: bool) -> bool {
    is_https && saved_origin.eq_ignore_ascii_case(current_origin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_encodes_login_form_safely() {
        let fields = vec![
            FormField {
                name: "email".to_owned(),
                kind: InputKind::Email,
                value: "user@example.com".to_owned(),
                required: true,
                min_length: 5,
            },
            FormField {
                name: "note".to_owned(),
                kind: InputKind::Text,
                value: "hello world".to_owned(),
                required: false,
                min_length: 0,
            },
        ];
        assert!(validate_form(&fields).is_empty());
        assert_eq!(encode_urlencoded(&fields), "email=user%40example.com&note=hello+world");
        assert!(allow_password_autofill("https://example.com", "https://example.com", true));
        assert!(!allow_password_autofill("https://example.com", "https://evil.com", true));
        assert!(!allow_password_autofill("http://example.com", "http://example.com", false));
    }
}
