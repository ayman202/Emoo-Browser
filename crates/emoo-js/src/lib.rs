use rustc_hash::FxHashMap;
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq)]
pub enum JsValue {
    Number(f64),
    String(String),
    Boolean(bool),
    Array(Vec<JsValue>),
    Object(FxHashMap<String, JsValue>),
    PromiseResolved(Box<JsValue>),
    Null,
    Undefined,
}

impl JsValue {
    pub fn is_truthy(&self) -> bool {
        match self {
            JsValue::Boolean(b) => *b,
            JsValue::Number(n) => *n != 0.0 && !n.is_nan(),
            JsValue::String(s) => !s.is_empty(),
            JsValue::Array(_) | JsValue::Object(_) | JsValue::PromiseResolved(_) => true,
            JsValue::Null | JsValue::Undefined => false,
        }
    }

    pub fn to_js_string(&self) -> String {
        match self {
            JsValue::Number(n) => {
                if n.fract() == 0.0 {
                    format!("{:.0}", n)
                } else {
                    n.to_string()
                }
            }
            JsValue::String(s) => s.clone(),
            JsValue::Boolean(b) => b.to_string(),
            JsValue::Array(items) => items
                .iter()
                .map(JsValue::to_js_string)
                .collect::<Vec<_>>()
                .join(","),
            JsValue::Object(_) => "[object Object]".to_owned(),
            JsValue::PromiseResolved(v) => format!("Promise<{}>", v.to_js_string()),
            JsValue::Null => "null".to_owned(),
            JsValue::Undefined => "undefined".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Ident(String),
    Number(f64),
    Str(String),
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Colon,
    Semi,
    Eq,
    EqEq,
    NotEq,
    Lt,
    Gt,
    LtEq,
    GtEq,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    AndAnd,
    OrOr,
    Bang,
    Dot,
    Eof,
}

fn tokenize(src: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        // Single-line comment // ...
        if ch == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        // Block comment /* ... */
        if ch == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
            continue;
        }
        if ch == '"' || ch == '\'' {
            let quote = ch;
            i += 1;
            let mut s = String::new();
            while i < chars.len() && chars[i] != quote {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 1;
                }
                s.push(chars[i]);
                i += 1;
            }
            i += 1;
            tokens.push(Token::Str(s));
            continue;
        }
        if ch.is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let num: String = chars[start..i].iter().collect();
            tokens.push(Token::Number(num.parse::<f64>().unwrap_or(0.0)));
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' || ch == '$' {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '$')
            {
                i += 1;
            }
            tokens.push(Token::Ident(chars[start..i].iter().collect()));
            continue;
        }
        let next = chars.get(i + 1).copied();
        match (ch, next) {
            ('=', Some('=')) => {
                i += 2;
                if chars.get(i) == Some(&'=') { i += 1; }
                tokens.push(Token::EqEq);
            }
            ('!', Some('=')) => {
                i += 2;
                if chars.get(i) == Some(&'=') { i += 1; }
                tokens.push(Token::NotEq);
            }
            ('<', Some('=')) => { i += 2; tokens.push(Token::LtEq); }
            ('>', Some('=')) => { i += 2; tokens.push(Token::GtEq); }
            ('&', Some('&')) => { i += 2; tokens.push(Token::AndAnd); }
            ('|', Some('|')) => { i += 2; tokens.push(Token::OrOr); }
            ('(', _) => { i += 1; tokens.push(Token::LParen); }
            (')', _) => { i += 1; tokens.push(Token::RParen); }
            ('{', _) => { i += 1; tokens.push(Token::LBrace); }
            ('}', _) => { i += 1; tokens.push(Token::RBrace); }
            ('[', _) => { i += 1; tokens.push(Token::LBracket); }
            (']', _) => { i += 1; tokens.push(Token::RBracket); }
            (',', _) => { i += 1; tokens.push(Token::Comma); }
            (':', _) => { i += 1; tokens.push(Token::Colon); }
            (';', _) => { i += 1; tokens.push(Token::Semi); }
            ('=', _) => { i += 1; tokens.push(Token::Eq); }
            ('<', _) => { i += 1; tokens.push(Token::Lt); }
            ('>', _) => { i += 1; tokens.push(Token::Gt); }
            ('+', _) => { i += 1; tokens.push(Token::Plus); }
            ('-', _) => { i += 1; tokens.push(Token::Minus); }
            ('*', _) => { i += 1; tokens.push(Token::Star); }
            ('/', _) => { i += 1; tokens.push(Token::Slash); }
            ('%', _) => { i += 1; tokens.push(Token::Percent); }
            ('!', _) => { i += 1; tokens.push(Token::Bang); }
            ('.', _) => { i += 1; tokens.push(Token::Dot); }
            _ => { i += 1; }
        }
    }
    tokens.push(Token::Eof);
    tokens
}

#[derive(Debug, Clone)]
struct JsFunction {
    params: Vec<String>,
    body: Vec<Token>,
}

/// طابور مهام دقيقة (Microtask Queue) لدعم Promises وqueueMicrotask داخل الحلقة الزمنية
#[derive(Debug, Clone)]
struct Microtask {
    func_name: String,
    arg: JsValue,
}

/// نواة JavaScript v0.6.0 معزولة بميزانية معالج (Gas Budget)
pub struct EmooJsRuntime {
    pub env: FxHashMap<String, JsValue>,
    pub dom_text: FxHashMap<String, String>,
    pub dom_attrs: FxHashMap<String, String>,
    pub console_logs: Vec<String>,
    functions: FxHashMap<String, JsFunction>,
    microtasks: VecDeque<Microtask>,
    gas_budget: usize,
    steps_used: usize,
}

impl EmooJsRuntime {
    pub fn new(gas_budget: usize) -> Self {
        Self {
            env: FxHashMap::default(),
            dom_text: FxHashMap::default(),
            dom_attrs: FxHashMap::default(),
            console_logs: Vec::new(),
            functions: FxHashMap::default(),
            microtasks: VecDeque::new(),
            gas_budget,
            steps_used: 0,
        }
    }

    pub fn eval_script(&mut self, source: &str) -> Result<JsValue, String> {
        let tokens = tokenize(source);
        let result = self.exec_tokens(&tokens)?;
        self.flush_microtasks()?;
        Ok(result)
    }

    /// تنفيذ جميع المهام الدقيقة المجدولة بعد انتهاء السكربت المتزامن
    pub fn flush_microtasks(&mut self) -> Result<usize, String> {
        let mut ran = 0;
        while let Some(task) = self.microtasks.pop_front() {
            self.consume_gas(2)?;
            if let Some(func) = self.functions.get(&task.func_name).cloned() {
                let saved = self.env.clone();
                if let Some(first_param) = func.params.first() {
                    self.env.insert(first_param.clone(), task.arg);
                }
                let _ = self.exec_tokens(&func.body)?;
                self.env = saved;
                ran += 1;
            }
        }
        Ok(ran)
    }

    fn consume_gas(&mut self, cost: usize) -> Result<(), String> {
        self.steps_used += cost;
        if self.steps_used > self.gas_budget {
            return Err("تم إيقاف السكربت لتجاوز ميزانية المعالج الآمنة (Gas Budget).".to_owned());
        }
        Ok(())
    }

    fn exec_tokens(&mut self, tokens: &[Token]) -> Result<JsValue, String> {
        let mut i = 0;
        let mut last = JsValue::Undefined;
        while i < tokens.len() && tokens[i] != Token::Eof {
            self.consume_gas(1)?;
            match &tokens[i] {
                Token::Semi => i += 1,
                Token::Ident(kw) if kw == "let" || kw == "const" || kw == "var" => {
                    i += 1;
                    let Token::Ident(name) = tokens[i].clone() else {
                        return Err("متوقع اسم متغير".to_owned());
                    };
                    i += 1;
                    if tokens.get(i) == Some(&Token::Eq) {
                        i += 1;
                    }
                    let val = self.parse_expr(tokens, &mut i)?;
                    self.env.insert(name, val.clone());
                    last = val;
                }
                Token::Ident(kw) if kw == "return" => {
                    i += 1;
                    return self.parse_expr(tokens, &mut i);
                }
                Token::Ident(kw) if kw == "throw" => {
                    i += 1;
                    let err_val = self.parse_expr(tokens, &mut i)?;
                    return Err(err_val.to_js_string());
                }
                Token::Ident(kw) if kw == "try" => {
                    i += 1;
                    let try_block = self.slice_block(tokens, &mut i)?;
                    let outcome = self.exec_tokens(&try_block);
                    if matches!(tokens.get(i), Some(Token::Ident(c)) if c == "catch") {
                        i += 1;
                        let mut err_name = None;
                        if tokens.get(i) == Some(&Token::LParen) {
                            i += 1;
                            if let Some(Token::Ident(n)) = tokens.get(i) {
                                err_name = Some(n.clone());
                                i += 1;
                            }
                            if tokens.get(i) == Some(&Token::RParen) { i += 1; }
                        }
                        let catch_block = self.slice_block(tokens, &mut i)?;
                        match outcome {
                            Ok(v) => last = v,
                            Err(msg) => {
                                if let Some(n) = err_name {
                                    self.env.insert(n, JsValue::String(msg));
                                }
                                last = self.exec_tokens(&catch_block)?;
                            }
                        }
                    } else {
                        last = outcome?;
                    }
                }
                Token::Ident(kw) if kw == "function" => {
                    i += 1;
                    let Token::Ident(fname) = tokens[i].clone() else {
                        return Err("متوقع اسم دالة".to_owned());
                    };
                    i += 1;
                    let mut params = Vec::new();
                    if tokens.get(i) == Some(&Token::LParen) { i += 1; }
                    while i < tokens.len() && tokens[i] != Token::RParen {
                        if let Token::Ident(p) = &tokens[i] { params.push(p.clone()); }
                        i += 1;
                    }
                    if tokens.get(i) == Some(&Token::RParen) { i += 1; }
                    let body = self.slice_block(tokens, &mut i)?;
                    self.functions.insert(fname, JsFunction { params, body });
                }
                Token::Ident(kw) if kw == "if" => {
                    i += 1;
                    if tokens.get(i) == Some(&Token::LParen) { i += 1; }
                    let cond = self.parse_expr(tokens, &mut i)?;
                    if tokens.get(i) == Some(&Token::RParen) { i += 1; }
                    let then_block = self.slice_block(tokens, &mut i)?;
                    let else_block = if matches!(tokens.get(i), Some(Token::Ident(e)) if e == "else") {
                        i += 1;
                        Some(self.slice_block(tokens, &mut i)?)
                    } else {
                        None
                    };
                    if cond.is_truthy() {
                        last = self.exec_tokens(&then_block)?;
                    } else if let Some(eb) = else_block {
                        last = self.exec_tokens(&eb)?;
                    }
                }
                Token::Ident(kw) if kw == "while" => {
                    i += 1;
                    let cond_tokens = self.slice_paren(tokens, &mut i)?;
                    let body = self.slice_block(tokens, &mut i)?;
                    loop {
                        self.consume_gas(1)?;
                        let mut ci = 0;
                        let cond = self.parse_expr(&cond_tokens, &mut ci)?;
                        if !cond.is_truthy() { break; }
                        last = self.exec_tokens(&body)?;
                    }
                }
                Token::Ident(kw) if kw == "for" => {
                    i += 1;
                    let header = self.slice_paren(tokens, &mut i)?;
                    let body = self.slice_block(tokens, &mut i)?;
                    let parts: Vec<&[Token]> = header.split(|t| *t == Token::Semi).collect();
                    if parts.len() == 3 {
                        let mut init = parts[0].to_vec();
                        init.push(Token::Eof);
                        self.exec_tokens(&init)?;
                        let mut cond = parts[1].to_vec();
                        cond.push(Token::Eof);
                        let mut step = parts[2].to_vec();
                        step.push(Token::Eof);
                        loop {
                            self.consume_gas(1)?;
                            let mut ci = 0;
                            if !self.parse_expr(&cond, &mut ci)?.is_truthy() { break; }
                            last = self.exec_tokens(&body)?;
                            self.exec_tokens(&step)?;
                        }
                    }
                }
                Token::Ident(name) if tokens.get(i + 1) == Some(&Token::Eq) => {
                    let var_name = name.clone();
                    i += 2;
                    let val = self.parse_expr(tokens, &mut i)?;
                    self.env.insert(var_name, val.clone());
                    last = val;
                }
                Token::Ident(obj_name)
                    if tokens.get(i + 1) == Some(&Token::Dot)
                        && matches!(tokens.get(i + 2), Some(Token::Ident(_)))
                        && tokens.get(i + 3) == Some(&Token::Eq) =>
                {
                    let obj = obj_name.clone();
                    let Some(Token::Ident(prop)) = tokens.get(i + 2).cloned() else {
                        unreachable!()
                    };
                    i += 4;
                    let val = self.parse_expr(tokens, &mut i)?;
                    if let Some(JsValue::Object(map)) = self.env.get_mut(&obj) {
                        map.insert(prop, val.clone());
                    }
                    last = val;
                }
                _ => {
                    last = self.parse_expr(tokens, &mut i)?;
                }
            }
        }
        Ok(last)
    }

    fn slice_paren(&self, tokens: &[Token], i: &mut usize) -> Result<Vec<Token>, String> {
        if tokens.get(*i) != Some(&Token::LParen) {
            return Err("متوقع (".to_owned());
        }
        *i += 1;
        let start = *i;
        let mut depth = 1;
        while *i < tokens.len() && depth > 0 {
            match tokens[*i] {
                Token::LParen => depth += 1,
                Token::RParen => depth -= 1,
                _ => {}
            }
            *i += 1;
        }
        Ok(tokens[start..*i - 1].to_vec())
    }

    fn slice_block(&self, tokens: &[Token], i: &mut usize) -> Result<Vec<Token>, String> {
        if tokens.get(*i) != Some(&Token::LBrace) {
            return Err("متوقع {".to_owned());
        }
        *i += 1;
        let start = *i;
        let mut depth = 1;
        while *i < tokens.len() && depth > 0 {
            match tokens[*i] {
                Token::LBrace => depth += 1,
                Token::RBrace => depth -= 1,
                _ => {}
            }
            *i += 1;
        }
        let mut slice = tokens[start..*i - 1].to_vec();
        slice.push(Token::Eof);
        Ok(slice)
    }

    fn parse_expr(&mut self, tokens: &[Token], i: &mut usize) -> Result<JsValue, String> {
        self.parse_or(tokens, i)
    }

    fn parse_or(&mut self, tokens: &[Token], i: &mut usize) -> Result<JsValue, String> {
        let mut left = self.parse_and(tokens, i)?;
        while tokens.get(*i) == Some(&Token::OrOr) {
            *i += 1;
            let right = self.parse_and(tokens, i)?;
            left = JsValue::Boolean(left.is_truthy() || right.is_truthy());
        }
        Ok(left)
    }

    fn parse_and(&mut self, tokens: &[Token], i: &mut usize) -> Result<JsValue, String> {
        let mut left = self.parse_cmp(tokens, i)?;
        while tokens.get(*i) == Some(&Token::AndAnd) {
            *i += 1;
            let right = self.parse_cmp(tokens, i)?;
            left = JsValue::Boolean(left.is_truthy() && right.is_truthy());
        }
        Ok(left)
    }

    fn parse_cmp(&mut self, tokens: &[Token], i: &mut usize) -> Result<JsValue, String> {
        let mut left = self.parse_add(tokens, i)?;
        while let Some(op) = tokens.get(*i).cloned() {
            let cmp = match op {
                Token::EqEq | Token::NotEq | Token::Lt | Token::Gt | Token::LtEq | Token::GtEq => op,
                _ => break,
            };
            *i += 1;
            let right = self.parse_add(tokens, i)?;
            left = match (cmp, &left, &right) {
                (Token::EqEq, a, b) => JsValue::Boolean(a == b),
                (Token::NotEq, a, b) => JsValue::Boolean(a != b),
                (Token::Lt, JsValue::Number(a), JsValue::Number(b)) => JsValue::Boolean(a < b),
                (Token::Gt, JsValue::Number(a), JsValue::Number(b)) => JsValue::Boolean(a > b),
                (Token::LtEq, JsValue::Number(a), JsValue::Number(b)) => JsValue::Boolean(a <= b),
                (Token::GtEq, JsValue::Number(a), JsValue::Number(b)) => JsValue::Boolean(a >= b),
                _ => JsValue::Boolean(false),
            };
        }
        Ok(left)
    }

    fn parse_add(&mut self, tokens: &[Token], i: &mut usize) -> Result<JsValue, String> {
        let mut left = self.parse_mul(tokens, i)?;
        while matches!(tokens.get(*i), Some(Token::Plus | Token::Minus)) {
            let is_plus = tokens[*i] == Token::Plus;
            *i += 1;
            let right = self.parse_mul(tokens, i)?;
            left = match (is_plus, left, right) {
                (true, JsValue::Number(a), JsValue::Number(b)) => JsValue::Number(a + b),
                (false, JsValue::Number(a), JsValue::Number(b)) => JsValue::Number(a - b),
                (true, a, b) => JsValue::String(format!("{}{}", a.to_js_string(), b.to_js_string())),
                _ => JsValue::Number(f64::NAN),
            };
        }
        Ok(left)
    }

    fn parse_mul(&mut self, tokens: &[Token], i: &mut usize) -> Result<JsValue, String> {
        let mut left = self.parse_primary(tokens, i)?;
        while matches!(tokens.get(*i), Some(Token::Star | Token::Slash | Token::Percent)) {
            let op = tokens[*i].clone();
            *i += 1;
            let right = self.parse_primary(tokens, i)?;
            left = match (op, left, right) {
                (Token::Star, JsValue::Number(a), JsValue::Number(b)) => JsValue::Number(a * b),
                (Token::Slash, JsValue::Number(a), JsValue::Number(b)) => JsValue::Number(a / b),
                (Token::Percent, JsValue::Number(a), JsValue::Number(b)) => JsValue::Number(a % b),
                _ => JsValue::Number(f64::NAN),
            };
        }
        Ok(left)
    }

    fn parse_primary(&mut self, tokens: &[Token], i: &mut usize) -> Result<JsValue, String> {
        self.consume_gas(1)?;
        match tokens.get(*i).cloned().unwrap_or(Token::Eof) {
            Token::Number(n) => { *i += 1; Ok(JsValue::Number(n)) }
            Token::Str(s) => { *i += 1; Ok(JsValue::String(s)) }
            Token::Bang => {
                *i += 1;
                Ok(JsValue::Boolean(!self.parse_primary(tokens, i)?.is_truthy()))
            }
            Token::LParen => {
                *i += 1;
                let v = self.parse_expr(tokens, i)?;
                if tokens.get(*i) == Some(&Token::RParen) { *i += 1; }
                Ok(v)
            }
            Token::LBracket => {
                *i += 1;
                let mut items = Vec::new();
                while *i < tokens.len() && tokens[*i] != Token::RBracket {
                    if tokens[*i] == Token::Comma { *i += 1; continue; }
                    items.push(self.parse_expr(tokens, i)?);
                }
                if tokens.get(*i) == Some(&Token::RBracket) { *i += 1; }
                Ok(JsValue::Array(items))
            }
            Token::LBrace => {
                *i += 1;
                let mut map = FxHashMap::default();
                while *i < tokens.len() && tokens[*i] != Token::RBrace {
                    if tokens[*i] == Token::Comma { *i += 1; continue; }
                    let key = match tokens.get(*i).cloned() {
                        Some(Token::Ident(k)) | Some(Token::Str(k)) => { *i += 1; k }
                        _ => break,
                    };
                    if tokens.get(*i) == Some(&Token::Colon) { *i += 1; }
                    let val = self.parse_expr(tokens, i)?;
                    map.insert(key, val);
                }
                if tokens.get(*i) == Some(&Token::RBrace) { *i += 1; }
                Ok(JsValue::Object(map))
            }
            Token::Ident(name) => {
                *i += 1;
                if name == "true" { return Ok(JsValue::Boolean(true)); }
                if name == "false" { return Ok(JsValue::Boolean(false)); }
                if name == "null" { return Ok(JsValue::Null); }
                if name == "undefined" { return Ok(JsValue::Undefined); }

                // queueMicrotask(callbackName)
                if name == "queueMicrotask" && tokens.get(*i) == Some(&Token::LParen) {
                    let args = self.parse_args(tokens, i)?;
                    if let Some(JsValue::String(fn_name)) = args.first() {
                        self.microtasks.push_back(Microtask {
                            func_name: fn_name.clone(),
                            arg: args.get(1).cloned().unwrap_or(JsValue::Undefined),
                        });
                    }
                    return Ok(JsValue::Undefined);
                }

                // Array indexing arr[idx]
                if tokens.get(*i) == Some(&Token::LBracket) {
                    *i += 1;
                    let idx_val = self.parse_expr(tokens, i)?;
                    if tokens.get(*i) == Some(&Token::RBracket) { *i += 1; }
                    if let (Some(JsValue::Array(items)), JsValue::Number(idx)) =
                        (self.env.get(&name), idx_val)
                    {
                        return Ok(items.get(idx as usize).cloned().unwrap_or(JsValue::Undefined));
                    }
                    return Ok(JsValue::Undefined);
                }

                // Member access or method call
                if tokens.get(*i) == Some(&Token::Dot) {
                    *i += 1;
                    let method = match tokens.get(*i).cloned() {
                        Some(Token::Ident(m)) => { *i += 1; m }
                        _ => return Ok(JsValue::Undefined),
                    };

                    if tokens.get(*i) == Some(&Token::LParen) {
                        let args = self.parse_args(tokens, i)?;
                        return self.call_member(&name, &method, args);
                    }

                    // Property reads: obj.prop, arr.length, str.length
                    return Ok(match self.env.get(&name) {
                        Some(JsValue::Object(map)) => map.get(&method).cloned().unwrap_or(JsValue::Undefined),
                        Some(JsValue::Array(items)) if method == "length" => JsValue::Number(items.len() as f64),
                        Some(JsValue::String(s)) if method == "length" => JsValue::Number(s.chars().count() as f64),
                        _ => JsValue::Undefined,
                    });
                }

                // Function call
                if tokens.get(*i) == Some(&Token::LParen) {
                    let args = self.parse_args(tokens, i)?;
                    if let Some(func) = self.functions.get(&name).cloned() {
                        let saved = self.env.clone();
                        for (p, arg) in func.params.iter().zip(args.into_iter()) {
                            self.env.insert(p.clone(), arg);
                        }
                        let res = self.exec_tokens(&func.body)?;
                        self.env = saved;
                        return Ok(res);
                    }
                    return Err(format!("دالة غير معرّفة: {name}"));
                }

                Ok(self.env.get(&name).cloned().unwrap_or(JsValue::Undefined))
            }
            _ => Ok(JsValue::Undefined),
        }
    }

    fn call_member(&mut self, obj: &str, method: &str, args: Vec<JsValue>) -> Result<JsValue, String> {
        if obj == "console" && method == "log" {
            let line = args.iter().map(JsValue::to_js_string).collect::<Vec<_>>().join(" ");
            self.console_logs.push(line);
            return Ok(JsValue::Undefined);
        }
        if obj == "document" {
            if method == "setText" && args.len() >= 2 {
                self.dom_text.insert(args[0].to_js_string(), args[1].to_js_string());
            } else if method == "getText" && !args.is_empty() {
                return Ok(self
                    .dom_text
                    .get(&args[0].to_js_string())
                    .cloned()
                    .map(JsValue::String)
                    .unwrap_or(JsValue::Null));
            } else if method == "setAttr" && args.len() >= 3 {
                let key = format!("{}:{}", args[0].to_js_string(), args[1].to_js_string());
                self.dom_attrs.insert(key, args[2].to_js_string());
            }
            return Ok(JsValue::Undefined);
        }
        if obj == "Math" {
            let a = match args.first() { Some(JsValue::Number(n)) => *n, _ => 0.0 };
            let b = match args.get(1) { Some(JsValue::Number(n)) => *n, _ => 0.0 };
            return Ok(JsValue::Number(match method {
                "max" => a.max(b),
                "min" => a.min(b),
                "floor" => a.floor(),
                "abs" => a.abs(),
                _ => f64::NAN,
            }));
        }
        if obj == "Promise" && method == "resolve" {
            let v = args.first().cloned().unwrap_or(JsValue::Undefined);
            return Ok(JsValue::PromiseResolved(Box::new(v)));
        }
        if method == "push" {
            if let Some(JsValue::Array(items)) = self.env.get_mut(obj) {
                for a in args {
                    items.push(a);
                }
                return Ok(JsValue::Number(items.len() as f64));
            }
        }
        if method == "then" {
            if let Some(JsValue::PromiseResolved(val)) = self.env.get(obj).cloned() {
                if let Some(JsValue::String(cb_name)) = args.first() {
                    self.microtasks.push_back(Microtask {
                        func_name: cb_name.clone(),
                        arg: *val,
                    });
                }
            }
            return Ok(JsValue::Undefined);
        }
        Ok(JsValue::Undefined)
    }

    fn parse_args(&mut self, tokens: &[Token], i: &mut usize) -> Result<Vec<JsValue>, String> {
        let mut args = Vec::new();
        if tokens.get(*i) != Some(&Token::LParen) { return Ok(args); }
        *i += 1;
        while *i < tokens.len() && tokens[*i] != Token::RParen {
            if tokens[*i] == Token::Comma { *i += 1; continue; }
            args.push(self.parse_expr(tokens, i)?);
        }
        if tokens.get(*i) == Some(&Token::RParen) { *i += 1; }
        Ok(args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executes_arrays_objects_for_try_catch_and_promises() {
        let mut rt = EmooJsRuntime::new(2000);
        let script = r#"
            let arr = [10, 20];
            arr.push(30);
            let meta = { name: "Emoo", ver: 6 };
            let sum = 0;
            for (let i = 0; i < arr.length; i = i + 1) {
                sum = sum + arr[i];
            }
            let caught = "";
            try { throw "boom"; } catch (e) { caught = e; }
            function onDone(v) { document.setText("status", meta.name + ":" + v); }
            let p = Promise.resolve(sum);
            p.then("onDone");
            caught
        "#;
        let out = rt.eval_script(script).unwrap();
        assert_eq!(out, JsValue::String("boom".to_owned()));
        assert_eq!(rt.dom_text.get("status").map(String::as_str), Some("Emoo:60"));
    }

    #[test]
    fn stops_infinite_loop_via_gas_budget() {
        let mut rt = EmooJsRuntime::new(60);
        assert!(rt.eval_script("while (true) { let x = 1; }").is_err());
    }
}
