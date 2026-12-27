//! The expression parser and its syntax tree.
//!
//! Its quirks are the language's: comparisons do not chain (`1 < 2 < 3` is a parse error), unary
//! `not` binds tighter than a comparison, and a second index on a field segment replaces the
//! first (`a[0][1]` reads `a[1]`).

use super::error::ExpressionError;
use super::token::{tokenize, IntLiteral, Token, TokenType, TokenValue, MAX_NESTING_DEPTH};

/// A function expressions can call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Function {
    Abs,
    Ceil,
    Completions,
    Floor,
    /// Lazy: only the branch the condition picks is evaluated.
    If,
    Indices,
    Joined,
    Len,
    Lookup,
    LookupAll,
    Max,
    Merge,
    Min,
    Occurrences,
    One,
    Ordered,
    Partitions,
    Portion,
    Replaced,
    Text,
    Total,
    /// Lazy: the second value is evaluated only when the first isn't there.
    ValueOr,
    Without,
}

impl Function {
    /// Every function, sorted by name as the unknown-function message lists them.
    pub const ALL: [Self; 23] = [
        Self::Abs,
        Self::Ceil,
        Self::Completions,
        Self::Floor,
        Self::If,
        Self::Indices,
        Self::Joined,
        Self::Len,
        Self::Lookup,
        Self::LookupAll,
        Self::Max,
        Self::Merge,
        Self::Min,
        Self::Occurrences,
        Self::One,
        Self::Ordered,
        Self::Partitions,
        Self::Portion,
        Self::Replaced,
        Self::Text,
        Self::Total,
        Self::ValueOr,
        Self::Without,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Abs => "abs",
            Self::Ceil => "ceil",
            Self::Completions => "completions",
            Self::Floor => "floor",
            Self::If => "if",
            Self::Indices => "indices",
            Self::Joined => "joined",
            Self::Len => "len",
            Self::Lookup => "lookup",
            Self::LookupAll => "lookup_all",
            Self::Max => "max",
            Self::Merge => "merge",
            Self::Min => "min",
            Self::Occurrences => "occurrences",
            Self::One => "one",
            Self::Ordered => "ordered",
            Self::Partitions => "partitions",
            Self::Portion => "portion",
            Self::Replaced => "replaced",
            Self::Text => "text",
            Self::Total => "total",
            Self::ValueOr => "value_or",
            Self::Without => "without",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|function| function.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    None,
    Bool(bool),
    /// Beyond `i64` it is refused when evaluated.
    Int(IntLiteral),
    Float(f64),
    Str(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    And,
    Or,
    Add,
    Sub,
    Mul,
    FloorDiv,
    Mod,
    Pow,
    Eq,
    Ne,
    Ge,
    Le,
    Gt,
    Lt,
    In,
    NotIn,
    Contains,
}

impl BinaryOp {
    /// The operator as the language writes it.
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::And => "and",
            Self::Or => "or",
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mul => "*",
            Self::FloorDiv => "//",
            Self::Mod => "%",
            Self::Pow => "**",
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Ge => ">=",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Lt => "<",
            Self::In => "in",
            Self::NotIn => "not_in",
            Self::Contains => "contains",
        }
    }

    fn from_token(kind: TokenType) -> Self {
        match kind {
            TokenType::And => Self::And,
            TokenType::Or => Self::Or,
            TokenType::Plus => Self::Add,
            TokenType::Minus => Self::Sub,
            TokenType::Star => Self::Mul,
            TokenType::SlashSlash => Self::FloorDiv,
            TokenType::Percent => Self::Mod,
            TokenType::EqEq => Self::Eq,
            TokenType::NotEq => Self::Ne,
            TokenType::Ge => Self::Ge,
            TokenType::Le => Self::Le,
            TokenType::Gt => Self::Gt,
            TokenType::Lt => Self::Lt,
            other => unreachable!("{other:?} is not a binary operator token"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

/// One segment of a field path: a name and an optional index expression.
pub type Segment = (String, Option<Box<Node>>);

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Literal(Literal),
    /// A field path, such as `actor.hp` or `items[0].name`.
    Field(Vec<Segment>),
    Unary(UnaryOp, Box<Node>),
    Binary(BinaryOp, Box<Node>, Box<Node>),
    Call(Function, Vec<Node>),
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
}

type ParseResult<T> = Result<T, ExpressionError>;

impl Parser {
    fn enter(&mut self) -> ParseResult<()> {
        self.depth += 1;
        if self.depth > MAX_NESTING_DEPTH {
            return Err(ExpressionError::new(format!(
                "Expression exceeds maximum nesting depth of {MAX_NESTING_DEPTH}."
            )));
        }
        Ok(())
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos]
    }

    fn advance(&mut self) -> Token {
        let token = self.tokens[self.pos].clone();
        self.pos += 1;
        token
    }

    fn expect(&mut self, kind: TokenType) -> ParseResult<Token> {
        let token = self.advance();
        if token.kind != kind {
            return Err(ExpressionError::at_position(
                format!("Expected {} but got {} ({})", kind.name(), token.kind.name(), token.value.repr()),
                token.position,
            ));
        }
        Ok(token)
    }

    fn take(&mut self, kinds: &[TokenType]) -> Option<Token> {
        kinds.contains(&self.peek().kind).then(|| self.advance())
    }

    fn expression(&mut self) -> ParseResult<Node> {
        self.enter()?;
        let result = self.logic();
        self.depth -= 1;
        result
    }

    fn logic(&mut self) -> ParseResult<Node> {
        let mut left = self.comparison()?;
        while let Some(op) = self.take(&[TokenType::And, TokenType::Or]) {
            let right = self.comparison()?;
            left = Node::Binary(BinaryOp::from_token(op.kind), Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn comparison(&mut self) -> ParseResult<Node> {
        let left = self.arithmetic()?;
        let kind = self.peek().kind;
        let op = match kind {
            TokenType::EqEq
            | TokenType::NotEq
            | TokenType::Ge
            | TokenType::Le
            | TokenType::Gt
            | TokenType::Lt => {
                self.advance();
                BinaryOp::from_token(kind)
            }
            TokenType::In => {
                self.advance();
                BinaryOp::In
            }
            TokenType::Not if self.tokens.get(self.pos + 1).is_some_and(|t| t.kind == TokenType::In) => {
                self.advance();
                self.advance();
                BinaryOp::NotIn
            }
            TokenType::Contains => {
                self.advance();
                BinaryOp::Contains
            }
            _ => return Ok(left),
        };
        let right = self.arithmetic()?;
        Ok(Node::Binary(op, Box::new(left), Box::new(right)))
    }

    fn arithmetic(&mut self) -> ParseResult<Node> {
        let mut left = self.term()?;
        while let Some(op) = self.take(&[TokenType::Plus, TokenType::Minus]) {
            let right = self.term()?;
            left = Node::Binary(BinaryOp::from_token(op.kind), Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn term(&mut self) -> ParseResult<Node> {
        let mut left = self.power()?;
        while let Some(op) = self.take(&[TokenType::Star, TokenType::SlashSlash, TokenType::Percent]) {
            let right = self.power()?;
            left = Node::Binary(BinaryOp::from_token(op.kind), Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn power(&mut self) -> ParseResult<Node> {
        let left = self.unary()?;
        if self.take(&[TokenType::StarStar]).is_some() {
            let right = self.power()?;
            return Ok(Node::Binary(BinaryOp::Pow, Box::new(left), Box::new(right)));
        }
        Ok(left)
    }

    fn unary(&mut self) -> ParseResult<Node> {
        if let Some(op) = self.take(&[TokenType::Not, TokenType::Minus]) {
            let operand = self.unary()?;
            let op = if op.kind == TokenType::Not { UnaryOp::Not } else { UnaryOp::Neg };
            return Ok(Node::Unary(op, Box::new(operand)));
        }
        self.primary()
    }

    fn primary(&mut self) -> ParseResult<Node> {
        self.enter()?;
        let result = self.primary_inner();
        self.depth -= 1;
        result
    }

    fn primary_inner(&mut self) -> ParseResult<Node> {
        let token = self.peek().clone();
        let literal = match (&token.kind, &token.value) {
            (TokenType::LParen, _) => {
                self.advance();
                let node = self.expression()?;
                self.expect(TokenType::RParen)?;
                return Ok(node);
            }
            (TokenType::Number, TokenValue::Int(literal)) => Literal::Int(literal.clone()),
            (TokenType::Number, TokenValue::Float(value)) => Literal::Float(*value),
            (TokenType::String, TokenValue::Text(text)) => Literal::Str(text.clone()),
            (TokenType::True, _) => Literal::Bool(true),
            (TokenType::False, _) => Literal::Bool(false),
            (TokenType::Null, _) => Literal::None,
            (TokenType::Ident, TokenValue::Text(name)) => {
                self.advance();
                if self.peek().kind == TokenType::LParen {
                    return self.function_call(name);
                }
                return self.field_access(name.clone());
            }
            _ => {
                return Err(ExpressionError::at_position(
                    format!("Unexpected token {} ({})", token.kind.name(), token.value.repr()),
                    token.position,
                ))
            }
        };
        self.advance();
        Ok(Node::Literal(literal))
    }

    fn field_access(&mut self, first: String) -> ParseResult<Node> {
        let mut segments: Vec<Segment> = vec![(first, None)];
        loop {
            match self.peek().kind {
                TokenType::Dot => {
                    self.advance();
                    let name = self.expect(TokenType::Ident)?;
                    segments.push((name.value.text().to_owned(), None));
                }
                TokenType::LBracket => {
                    self.advance();
                    let index = self.expression()?;
                    self.expect(TokenType::RBracket)?;
                    // A second index replaces the segment's first.
                    segments.last_mut().expect("a first segment").1 = Some(Box::new(index));
                }
                _ => break,
            }
        }
        Ok(Node::Field(segments))
    }

    fn function_call(&mut self, name: &str) -> ParseResult<Node> {
        let Some(function) = Function::parse(name) else {
            let available: Vec<&str> = Function::ALL.map(Function::name).to_vec();
            return Err(ExpressionError::new(format!(
                "'{name}' is not an available function. Available: {}.",
                available.join(", ")
            )));
        };
        self.expect(TokenType::LParen)?;
        let mut args = Vec::new();
        if self.peek().kind != TokenType::RParen {
            args.push(self.expression()?);
            while self.take(&[TokenType::Comma]).is_some() {
                args.push(self.expression()?);
            }
        }
        self.expect(TokenType::RParen)?;
        if function == Function::If && args.len() != 3 {
            return Err(ExpressionError::new(format!(
                "if() takes exactly three arguments, a condition and the value for each answer ({} given)",
                args.len()
            )));
        }
        if function == Function::ValueOr && args.len() != 2 {
            return Err(ExpressionError::new(format!(
                "value_or() takes exactly two arguments, a value and what to use when it isn't there ({} given)",
                args.len()
            )));
        }
        Ok(Node::Call(function, args))
    }
}

pub fn parse_expression(expr: &str) -> Result<Node, ExpressionError> {
    let tokens = tokenize(expr)?;
    let mut parser = Parser { tokens, pos: 0, depth: 0 };
    let node = parser.expression()?;
    parser.expect(TokenType::Eof)?;
    Ok(node)
}

#[cfg(test)]
mod tests {
    use super::{parse_expression, Function};

    #[test]
    fn functions_are_listed_by_name() {
        assert!(Function::ALL.windows(2).all(|pair| pair[0].name() < pair[1].name()));
    }

    #[test]
    fn if_takes_exactly_three_arguments() {
        assert!(parse_expression("if(a, 1, 0)").is_ok());
        for text in ["if()", "if(a)", "if(a, 1)", "if(a, 1, 2, 3)"] {
            let error = parse_expression(text).expect_err(text);
            assert!(error.message.contains("exactly three arguments"), "{}", error.message);
        }
        // A field may still be called `if`.
        assert!(parse_expression("if.a == 1").is_ok());
    }
}
