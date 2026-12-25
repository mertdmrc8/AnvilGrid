//! Excel formül sözcük çözümleyici (Lexer).
//! Sayılar, metinler, hücre/sayfa başvuruları (`Sayfa2!$A$1`), işleçler ve hata sabitlerini ayrıştırır.

#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    Number(f64),
    String(String),
    Bool(bool),
    Error(String),
    /// Tanımlayıcı veya hücre başvurusu (`SUM`, `A1`, `$B$12`, `Sheet2!A1`, `'Sayfa 2'!A1`).
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Ampersand,
    Percent,
    Eq,
    Neq,
    Lt,
    Le,
    Gt,
    Ge,
    LParen,
    RParen,
    Comma,
    Colon,
    Eof,
}

/// Tek bir formülde izin verilen azami token sayısı (DoS / yığın taşması koruması).
pub const MAX_FORMULA_TOKENS: usize = 4096;

/// Kanonik (İngilizce/normalize) Excel formülünü token listesine ayırır.
pub fn tokenize(input: &str) -> Result<Vec<Token>, String> {
    let s = input.trim().strip_prefix('=').unwrap_or(input.trim());
    let chars: Vec<char> = s.chars().collect();
    let mut tokens = Vec::with_capacity(16);
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if tokens.len() >= MAX_FORMULA_TOKENS {
            return Err("Formül azami token sınırını aştı".to_string());
        }

        // Metin sabiti "..."
        if ch == '"' {
            i += 1;
            let mut buf = String::new();
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == '"' {
                    if i + 1 < chars.len() && chars[i + 1] == '"' {
                        buf.push('"');
                        i += 2;
                    } else {
                        i += 1;
                        closed = true;
                        break;
                    }
                } else {
                    buf.push(chars[i]);
                    i += 1;
                }
            }
            if !closed {
                return Err("Kapanmamış metin tırnağı".to_string());
            }
            tokens.push(Token::String(buf));
            continue;
        }

        // Tırnaklı sayfa adı başvurusu: 'Sayfa 2'!$A$1, 'Ocak 2026:Mart 2026'!B2, 'Ocak 2026':'Mart 2026'!B2
        if ch == '\'' {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' {
                    i += 1;
                    if i < chars.len() && chars[i] == '\'' {
                        i += 1;
                    } else {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            // 3B tırnaklı sayfa aralığı: 'Ocak 2026':'Mart 2026'!B2 veya 'Ocak 2026':Mart!B2
            if i < chars.len() && chars[i] == ':' {
                i += 1;
                if i < chars.len() && chars[i] == '\'' {
                    i += 1;
                    while i < chars.len() {
                        if chars[i] == '\'' {
                            i += 1;
                            if i < chars.len() && chars[i] == '\'' {
                                i += 1;
                            } else {
                                break;
                            }
                        } else {
                            i += 1;
                        }
                    }
                } else {
                    while i < chars.len()
                        && (chars[i].is_alphanumeric() || matches!(chars[i], '$' | '_' | '.'))
                    {
                        i += 1;
                    }
                }
            }
            if i < chars.len() && chars[i] == '!' {
                i += 1;
                while i < chars.len()
                    && (chars[i].is_alphanumeric() || chars[i] == '$' || chars[i] == '_')
                {
                    i += 1;
                }
                let raw: String = chars[start..i].iter().collect();
                tokens.push(Token::Ident(raw));
                continue;
            }
            return Err("Geçersiz sayfa başvurusu".to_string());
        }

        // Excel hata sabitleri (#DIV/0!, #VALUE!, #REF!, #NAME?, #N/A, #NUM!)
        if ch == '#' {
            let start = i;
            i += 1;
            while i < chars.len()
                && (chars[i].is_alphanumeric()
                    || matches!(chars[i], '/' | '!' | '?' | '_'))
            {
                i += 1;
            }
            let err: String = chars[start..i].iter().collect();
            tokens.push(Token::Error(err));
            continue;
        }

        // Sayılar (tam, ondalık, bilimsel 1.5e-3)
        if ch.is_ascii_digit() || (ch == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit())
        {
            let start = i;
            let mut has_dot = ch == '.';
            let mut has_exp = false;
            i += 1;
            while i < chars.len() {
                let c = chars[i];
                if c.is_ascii_digit() {
                    i += 1;
                } else if c == '.' && !has_dot && !has_exp {
                    has_dot = true;
                    i += 1;
                } else if (c == 'e' || c == 'E') && !has_exp && i + 1 < chars.len() {
                    let mut look = i + 1;
                    if look < chars.len() && (chars[look] == '+' || chars[look] == '-') {
                        look += 1;
                    }
                    if look < chars.len() && chars[look].is_ascii_digit() {
                        has_exp = true;
                        i = look;
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
            let num_str: String = chars[start..i].iter().collect();
            let v = num_str
                .parse::<f64>()
                .map_err(|_| format!("Geçersiz sayı: {}", num_str))?;
            tokens.push(Token::Number(v));
            continue;
        }

        // Tanımlayıcılar, hücre başvuruları ($A$1), sayfa!hücre (Sayfa2!A1)
        if ch.is_alphabetic() || ch == '$' || ch == '_' {
            let start = i;
            i += 1;
            while i < chars.len()
                && (chars[i].is_alphanumeric()
                    || matches!(chars[i], '$' | '_' | '.'))
            {
                i += 1;
            }
            if i < chars.len() && chars[i] == '!' {
                i += 1;
                while i < chars.len()
                    && (chars[i].is_alphanumeric() || chars[i] == '$' || chars[i] == '_')
                {
                    i += 1;
                }
            }
            let ident: String = chars[start..i].iter().collect();
            if ident.eq_ignore_ascii_case("TRUE") {
                tokens.push(Token::Bool(true));
            } else if ident.eq_ignore_ascii_case("FALSE") {
                tokens.push(Token::Bool(false));
            } else {
                tokens.push(Token::Ident(ident));
            }
            continue;
        }

        // İki karakterli karşılaştırma işleçleri
        if i + 1 < chars.len() {
            match (ch, chars[i + 1]) {
                ('<', '>') => {
                    tokens.push(Token::Neq);
                    i += 2;
                    continue;
                }
                ('<', '=') => {
                    tokens.push(Token::Le);
                    i += 2;
                    continue;
                }
                ('>', '=') => {
                    tokens.push(Token::Ge);
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }

        match ch {
            '+' => tokens.push(Token::Plus),
            '-' => tokens.push(Token::Minus),
            '*' => tokens.push(Token::Star),
            '/' => tokens.push(Token::Slash),
            '^' => tokens.push(Token::Caret),
            '&' => tokens.push(Token::Ampersand),
            '%' => tokens.push(Token::Percent),
            '=' => tokens.push(Token::Eq),
            '<' => tokens.push(Token::Lt),
            '>' => tokens.push(Token::Gt),
            '(' => tokens.push(Token::LParen),
            ')' => tokens.push(Token::RParen),
            ',' | ';' => tokens.push(Token::Comma),
            ':' => tokens.push(Token::Colon),
            other => return Err(format!("Beklenmeyen karakter: '{}'", other)),
        }
        i += 1;
    }

    tokens.push(Token::Eof);
    Ok(tokens)
}
