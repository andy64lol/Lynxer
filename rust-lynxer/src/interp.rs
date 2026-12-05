//! Tree-walking interpreter. Variables live in a stack of function frames:
//! frame 0 is the top-level scope shared by `setup()` and `main()`, and every
//! call pushes a frame. Lookups walk the whole stack, which reproduces the
//! C++ environment's observed behaviour (a callee can see its caller's locals;
//! declarations still never escape their frame).

use std::collections::HashMap;
use std::io::{BufRead, Write};

use crate::ast::{CatchSelector, Expression, Function, Program, Statement, StatementKind};
use crate::error::Diagnostic;
use crate::ops::{apply_binary, apply_unary};
use crate::types::convert;
use crate::value::{value_to_string, Value};

#[derive(Clone)]
struct Variable {
    type_name: String,
    value: Value,
    constant: bool,
}

enum Flow {
    Normal,
    Break,
    Continue,
    Return(Value),
}

pub struct Interpreter<'a> {
    program: &'a Program,
    frames: Vec<HashMap<String, Variable>>,
    setup_in_progress: bool,
    main_override: Option<String>,
    active_exception_info: String,
    active_exception_code: String,
}

impl<'a> Interpreter<'a> {
    pub fn new(program: &'a Program) -> Self {
        Self {
            program,
            frames: vec![HashMap::new()],
            setup_in_progress: false,
            main_override: None,
            active_exception_info: String::new(),
            active_exception_code: String::new(),
        }
    }

    pub fn run(&mut self) -> Result<(), Diagnostic> {
        if let Some(setup) = self.program.functions.get("setup") {
            self.setup_in_progress = true;
            for parameter in &setup.parameters {
                let Some(default) = &parameter.default else {
                    self.setup_in_progress = false;
                    return Err(Diagnostic::new(
                        "setup() parameters must have defaults",
                        0,
                        0,
                    ));
                };
                let value = self.evaluate(default)?;
                let value = convert(value, &parameter.type_name, 0, 0)?;
                self.frames[0].insert(
                    parameter.name.clone(),
                    Variable {
                        type_name: parameter.type_name.clone(),
                        value,
                        constant: false,
                    },
                );
            }
            self.execute_statements(&setup.statements)?;
            self.setup_in_progress = false;
        }

        let entry_name = self
            .main_override
            .clone()
            .unwrap_or_else(|| "main".to_string());
        let Some(entry) = self.program.functions.get(&entry_name) else {
            return Err(Diagnostic::new(
                format!("entry-point function '{entry_name}' was not found"),
                0,
                0,
            ));
        };
        self.invoke(entry, Vec::new(), 0, 0)?;
        Ok(())
    }

    fn invoke(
        &mut self,
        function: &Function,
        arguments: Vec<Value>,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        if arguments.len() > function.parameters.len() {
            return Err(Diagnostic::new(
                format!(
                    "function '{}' expects at most {} arguments, received {}",
                    function.name,
                    function.parameters.len(),
                    arguments.len()
                ),
                line,
                column,
            ));
        }

        self.frames.push(HashMap::new());
        let result = (|| {
            for (index, parameter) in function.parameters.iter().enumerate() {
                let value = if index < arguments.len() {
                    arguments[index].clone()
                } else if let Some(default) = &parameter.default {
                    self.evaluate(default)?
                } else {
                    return Err(Diagnostic::new(
                        format!(
                            "function '{}' expects at least {} arguments, received {}",
                            function.name,
                            index + 1,
                            arguments.len()
                        ),
                        line,
                        column,
                    ));
                };
                let value = convert(value, &parameter.type_name, line, column)?;
                self.frames.last_mut().expect("pushed frame").insert(
                    parameter.name.clone(),
                    Variable {
                        type_name: parameter.type_name.clone(),
                        value,
                        constant: false,
                    },
                );
            }

            let mut result = Value::None;
            match self.execute_statements(&function.statements)? {
                Flow::Return(value) => result = value,
                _ => {}
            }
            if let Some(return_type) = &function.return_type {
                result = convert(result, return_type, line, column)?;
            }
            Ok(result)
        })();
        self.frames.pop();
        result
    }

    fn execute_statements(&mut self, statements: &[Statement]) -> Result<Flow, Diagnostic> {
        for statement in statements {
            let flow = self.execute_statement(statement)?;
            if !matches!(flow, Flow::Normal) {
                return Ok(flow);
            }
        }
        Ok(Flow::Normal)
    }

    fn execute_statement(&mut self, statement: &Statement) -> Result<Flow, Diagnostic> {
        let (line, column) = (statement.line, statement.column);
        match &statement.kind {
            StatementKind::Declare {
                type_name,
                name,
                value,
                constant,
            } => {
                let value = self.evaluate(value)?;
                let value = convert(value, type_name, line, column)?;
                self.frames.last_mut().expect("frame").insert(
                    name.clone(),
                    Variable {
                        type_name: type_name.clone(),
                        value,
                        constant: *constant,
                    },
                );
                Ok(Flow::Normal)
            }
            StatementKind::Assign { name, value } => {
                let value = self.evaluate(value)?;
                self.assign(name, value, line, column)?;
                Ok(Flow::Normal)
            }
            StatementKind::Expression(expression) => {
                self.evaluate(expression)?;
                Ok(Flow::Normal)
            }
            StatementKind::If {
                branches,
                else_body,
            } => {
                for (condition, body) in branches {
                    if self.evaluate(condition)?.is_truthy() {
                        return self.execute_statements(body);
                    }
                }
                if let Some(body) = else_body {
                    return self.execute_statements(body);
                }
                Ok(Flow::Normal)
            }
            StatementKind::While { condition, body } => {
                while self.evaluate(condition)?.is_truthy() {
                    match self.execute_statements(body)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                }
                Ok(Flow::Normal)
            }
            StatementKind::DoWhile { condition, body } => {
                loop {
                    match self.execute_statements(body)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                    if let Some(condition) = condition {
                        if !self.evaluate(condition)?.is_truthy() {
                            break;
                        }
                    }
                }
                Ok(Flow::Normal)
            }
            StatementKind::For {
                initializer,
                condition,
                update,
                body,
            } => {
                self.execute_statement(initializer)?;
                while self.evaluate(condition)?.is_truthy() {
                    match self.execute_statements(body)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                    self.execute_statement(update)?;
                }
                Ok(Flow::Normal)
            }
            StatementKind::RangeFor {
                type_name,
                name,
                start,
                end,
                inclusive,
                step,
                body,
            } => {
                let start_value = self.evaluate(start)?;
                let end_value = self.evaluate(end)?;
                let step_value = match step {
                    Some(step) => self.evaluate(step)?,
                    None => Value::Int(1),
                };
                let (start_integer, end_integer, step_integer) =
                    match (&start_value, &end_value, &step_value) {
                        (Value::Int(start), Value::Int(end), Value::Int(step)) => {
                            (*start, *end, *step)
                        }
                        _ => {
                            return Err(Diagnostic::new(
                                "for range bounds and step must be integers",
                                line,
                                column,
                            ));
                        }
                    };
                if step_integer == 0 {
                    return Err(Diagnostic::new(
                        "for range step must not be zero",
                        line,
                        column,
                    ));
                }
                let resolved_type = if type_name.is_empty() {
                    "int"
                } else {
                    type_name.as_str()
                };
                let start_value = convert(Value::Int(start_integer), resolved_type, line, column)?;
                self.frames.last_mut().expect("frame").insert(
                    name.clone(),
                    Variable {
                        type_name: resolved_type.to_string(),
                        value: start_value,
                        constant: false,
                    },
                );
                let ascending = step_integer > 0;
                let mut value = start_integer;
                loop {
                    let in_range = if ascending {
                        if *inclusive {
                            value <= end_integer
                        } else {
                            value < end_integer
                        }
                    } else if *inclusive {
                        value >= end_integer
                    } else {
                        value > end_integer
                    };
                    if !in_range {
                        break;
                    }
                    let converted = convert(Value::Int(value), resolved_type, line, column)?;
                    self.assign(name, converted, line, column)?;
                    match self.execute_statements(body)? {
                        Flow::Break => break,
                        Flow::Return(result) => return Ok(Flow::Return(result)),
                        _ => {}
                    }
                    value = value.wrapping_add(step_integer);
                }
                Ok(Flow::Normal)
            }
            StatementKind::Iterate { count, body } => {
                let count_value = self.evaluate(count)?;
                let Value::Int(count_value) = count_value else {
                    return Err(Diagnostic::new(
                        "iterate() count must be an integer",
                        line,
                        column,
                    ));
                };
                let mut index = 0i64;
                while index < count_value {
                    match self.execute_statements(body)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                    index += 1;
                }
                Ok(Flow::Normal)
            }
            StatementKind::Forever { body } => {
                loop {
                    match self.execute_statements(body)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                }
                Ok(Flow::Normal)
            }
            StatementKind::Switch { value, cases } => {
                let subject = self.evaluate(value)?;
                let mut default_body: Option<&[Statement]> = None;
                for case in cases {
                    let Some(pattern) = &case.pattern else {
                        default_body = Some(&case.body);
                        continue;
                    };
                    let mut bindings = Vec::new();
                    if !self.match_pattern(pattern, &subject, &mut bindings)? {
                        continue;
                    }
                    let saved: Vec<(String, Option<Variable>)> = bindings
                        .iter()
                        .map(|(name, _)| {
                            (
                                name.clone(),
                                self.frames
                                    .last()
                                    .and_then(|frame| frame.get(name))
                                    .cloned(),
                            )
                        })
                        .collect();
                    for (name, binding) in bindings {
                        self.frames.last_mut().expect("frame").insert(
                            name,
                            Variable {
                                type_name: "any".to_string(),
                                value: binding,
                                constant: false,
                            },
                        );
                    }
                    let result = self.execute_statements(&case.body);
                    for (name, previous) in saved {
                        match previous {
                            Some(variable) => {
                                self.frames
                                    .last_mut()
                                    .expect("frame")
                                    .insert(name, variable);
                            }
                            None => {
                                self.frames.last_mut().expect("frame").remove(&name);
                            }
                        }
                    }
                    return result;
                }
                if let Some(body) = default_body {
                    return self.execute_statements(body);
                }
                Ok(Flow::Normal)
            }
            StatementKind::Try {
                body,
                catches,
                finally,
            } => {
                let mut pending_flow: Option<Flow> = None;
                let mut pending_error: Option<Diagnostic> = None;
                match self.execute_statements(body) {
                    Ok(flow) => {
                        if !matches!(flow, Flow::Normal) {
                            pending_flow = Some(flow);
                        }
                    }
                    Err(error) => {
                        let handler = catches.iter().find(|clause| match &clause.selector {
                            CatchSelector::All | CatchSelector::Bind(_) => true,
                            CatchSelector::Code(code) => *code == error.code(),
                        });
                        if let Some(clause) = handler {
                            let previous_info = std::mem::take(&mut self.active_exception_info);
                            let previous_code = std::mem::take(&mut self.active_exception_code);
                            self.active_exception_info = format!(
                                "Traceback (most recent call last):\n  File \"<program>\", line {}, column {}\n{}",
                                error.line, error.column, error.message
                            );
                            self.active_exception_code = error.code();
                            let mut outcome = Ok(Flow::Normal);
                            if let CatchSelector::Bind(name) = &clause.selector {
                                if let Err(bind_error) = self.bind_catch_variable(
                                    name,
                                    &error.message,
                                    clause.line,
                                    clause.column,
                                ) {
                                    outcome = Err(bind_error);
                                }
                            }
                            if outcome.is_ok() {
                                outcome = self.execute_statements(&clause.body);
                            }
                            self.active_exception_info = previous_info;
                            self.active_exception_code = previous_code;
                            match outcome {
                                Ok(flow) => {
                                    if !matches!(flow, Flow::Normal) {
                                        pending_flow = Some(flow);
                                    }
                                }
                                Err(new_error) => pending_error = Some(new_error),
                            }
                        } else {
                            pending_error = Some(error);
                        }
                    }
                }
                if let Some(finally_body) = finally {
                    match self.execute_statements(finally_body) {
                        Ok(flow) => {
                            if !matches!(flow, Flow::Normal) {
                                pending_flow = Some(flow);
                                pending_error = None;
                            }
                        }
                        Err(error) => {
                            pending_error = Some(error);
                            pending_flow = None;
                        }
                    }
                }
                if let Some(error) = pending_error {
                    return Err(error);
                }
                Ok(pending_flow.unwrap_or(Flow::Normal))
            }
            StatementKind::Break => Ok(Flow::Break),
            StatementKind::Continue => Ok(Flow::Continue),
            StatementKind::Return(value) => {
                let value = match value {
                    Some(expression) => self.evaluate(expression)?,
                    None => Value::None,
                };
                Ok(Flow::Return(value))
            }
        }
    }

    fn evaluate(&mut self, expression: &Expression) -> Result<Value, Diagnostic> {
        match expression {
            Expression::None => Ok(Value::None),
            Expression::Bool(value) => Ok(Value::Bool(*value)),
            Expression::Int(value) => Ok(Value::Int(*value)),
            Expression::Float(value) => Ok(Value::Float(*value)),
            Expression::Str(value) => Ok(Value::Str(value.clone())),
            Expression::Char(value) => Ok(Value::Char(value.clone())),
            Expression::List(elements) => {
                let mut values = Vec::with_capacity(elements.len());
                for element in elements {
                    values.push(self.evaluate(element)?);
                }
                Ok(Value::List(std::rc::Rc::new(values)))
            }
            Expression::Tuple(elements) => {
                let mut values = Vec::with_capacity(elements.len());
                for element in elements {
                    values.push(self.evaluate(element)?);
                }
                Ok(Value::Tuple(std::rc::Rc::new(values)))
            }
            Expression::Interp { parts, .. } => {
                let mut output = String::new();
                for part in parts {
                    match part {
                        crate::ast::InterpPart::Literal(text) => output.push_str(text),
                        crate::ast::InterpPart::Expression(expression) => {
                            output.push_str(&value_to_string(&self.evaluate(expression)?));
                        }
                    }
                }
                Ok(Value::Str(output))
            }
            Expression::Coerce {
                expression,
                type_name,
                line,
                column,
            } => {
                let value = self.evaluate(expression)?;
                convert(value, type_name, *line, *column)
            }
            Expression::Variable { name, line, column } => self.get(name, *line, *column),
            Expression::Unary {
                operation,
                operand,
                line,
                column,
            } => {
                let value = self.evaluate(operand)?;
                apply_unary(operation, value, *line, *column)
            }
            Expression::Binary {
                operation,
                left,
                right,
                line,
                column,
            } => {
                let left_value = self.evaluate(left)?;
                if operation == "and" || operation == "&&" {
                    if !left_value.is_truthy() {
                        return Ok(Value::Bool(false));
                    }
                    return Ok(Value::Bool(self.evaluate(right)?.is_truthy()));
                }
                if operation == "or" || operation == "||" {
                    if left_value.is_truthy() {
                        return Ok(Value::Bool(true));
                    }
                    return Ok(Value::Bool(self.evaluate(right)?.is_truthy()));
                }
                let right_value = self.evaluate(right)?;
                apply_binary(operation, left_value, right_value, *line, *column)
            }
            Expression::Call {
                name,
                arguments,
                line,
                column,
            } => {
                let mut values = Vec::with_capacity(arguments.len());
                for argument in arguments {
                    values.push(self.evaluate(argument)?);
                }
                self.call(name, values, *line, *column)
            }
            Expression::Dot {
                object,
                field,
                line,
                column,
            } => {
                let value = self.evaluate(object)?;
                Err(Diagnostic::new(
                    format!(
                        "value of type '{}' has no field '{}'",
                        value.type_name(),
                        field
                    ),
                    *line,
                    *column,
                ))
            }
        }
    }

    fn get(&self, name: &str, line: i32, column: i32) -> Result<Value, Diagnostic> {
        for frame in self.frames.iter().rev() {
            if let Some(variable) = frame.get(name) {
                return Ok(variable.value.clone());
            }
        }
        Err(Diagnostic::new(
            format!("unknown variable '{name}'"),
            line,
            column,
        ))
    }

    fn assign(
        &mut self,
        name: &str,
        value: Value,
        line: i32,
        column: i32,
    ) -> Result<(), Diagnostic> {
        for frame in self.frames.iter_mut().rev() {
            if let Some(variable) = frame.get_mut(name) {
                if variable.constant {
                    return Err(Diagnostic::new(
                        format!("variable '{name}' is constant and cannot be reassigned"),
                        line,
                        column,
                    ));
                }
                let converted = convert(value, &variable.type_name, line, column)?;
                variable.value = converted;
                return Ok(());
            }
        }
        Err(Diagnostic::new(
            format!("unknown variable '{name}'"),
            line,
            column,
        ))
    }

    fn call(
        &mut self,
        name: &str,
        arguments: Vec<Value>,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        let mut function_name = name;
        if let Some(stripped) = function_name.strip_prefix("global.") {
            function_name = stripped;
        }
        if let Some(function) = self.program.functions.get(function_name) {
            return self.invoke_function(function, arguments, line, column);
        }
        let last = function_name.rsplit('.').next().unwrap_or(function_name);
        if let Some(function) = self.program.functions.get(last) {
            return self.invoke_function(function, arguments, line, column);
        }
        self.call_builtin(function_name, arguments, line, column)
    }

    fn invoke_function(
        &mut self,
        function: &Function,
        arguments: Vec<Value>,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        self.invoke(function, arguments, line, column)
    }

    fn call_builtin(
        &mut self,
        name: &str,
        arguments: Vec<Value>,
        line: i32,
        column: i32,
    ) -> Result<Value, Diagnostic> {
        match name {
            "print" | "printf" => {
                let mut output = String::new();
                for argument in &arguments {
                    output.push_str(&value_to_string(argument));
                }
                print!("{output}");
                let _ = std::io::stdout().flush();
                Ok(Value::None)
            }
            "println" | "printlnf" => {
                let mut output = String::new();
                for argument in &arguments {
                    output.push_str(&value_to_string(argument));
                }
                println!("{output}");
                let _ = std::io::stdout().flush();
                Ok(Value::None)
            }
            "input" => {
                if arguments.len() > 1 {
                    return Err(Diagnostic::new(
                        "input() takes 0 or 1 arguments",
                        line,
                        column,
                    ));
                }
                if let Some(prompt) = arguments.first() {
                    print!("{}", value_to_string(prompt));
                    let _ = std::io::stdout().flush();
                }
                self.read_line(line, column)
            }
            "inputln" => {
                if arguments.len() > 1 {
                    return Err(Diagnostic::new(
                        "inputln() takes 0 or 1 arguments",
                        line,
                        column,
                    ));
                }
                if let Some(prompt) = arguments.first() {
                    println!("{}", value_to_string(prompt));
                    let _ = std::io::stdout().flush();
                }
                self.read_line(line, column)
            }
            "strOf" => {
                require_arity(
                    &arguments,
                    1,
                    "strOf() takes exactly 1 argument",
                    line,
                    column,
                )?;
                Ok(Value::Str(value_to_string(&arguments[0])))
            }
            "intOf" => {
                require_arity(
                    &arguments,
                    1,
                    "intOf() takes exactly 1 argument",
                    line,
                    column,
                )?;
                match &arguments[0] {
                    Value::Int(value) => Ok(Value::Int(*value)),
                    Value::Float(value) => Ok(Value::Int(*value as i64)),
                    Value::Bool(value) => Ok(Value::Int(if *value { 1 } else { 0 })),
                    Value::Str(text) => match parse_loose_double(text) {
                        Some(value) => Ok(Value::Int(value as i64)),
                        None => Err(Diagnostic::new(
                            format!("Cannot convert '{}' to int", value_to_string(&arguments[0])),
                            line,
                            column,
                        )),
                    },
                    other => Err(Diagnostic::new(
                        format!("Cannot convert '{}' to int", value_to_string(other)),
                        line,
                        column,
                    )),
                }
            }
            "floatOf" => {
                require_arity(
                    &arguments,
                    1,
                    "floatOf() takes exactly 1 argument",
                    line,
                    column,
                )?;
                match &arguments[0] {
                    Value::Int(value) => Ok(Value::Float(*value as f64)),
                    Value::Float(value) => Ok(Value::Float(*value)),
                    Value::Bool(value) => Ok(Value::Float(if *value { 1.0 } else { 0.0 })),
                    Value::Str(text) => match parse_loose_double(text) {
                        Some(value) => Ok(Value::Float(value)),
                        None => Err(Diagnostic::new(
                            format!(
                                "Cannot convert '{}' to float",
                                value_to_string(&arguments[0])
                            ),
                            line,
                            column,
                        )),
                    },
                    other => Err(Diagnostic::new(
                        format!("Cannot convert '{}' to float", value_to_string(other)),
                        line,
                        column,
                    )),
                }
            }
            "returnLength" => {
                require_arity(
                    &arguments,
                    1,
                    "returnLength() takes exactly 1 argument",
                    line,
                    column,
                )?;
                match &arguments[0] {
                    Value::Str(text) => Ok(Value::Int(text.chars().count() as i64)),
                    Value::List(items) => Ok(Value::Int(items.len() as i64)),
                    Value::Tuple(items) => Ok(Value::Int(items.len() as i64)),
                    other => Err(Diagnostic::new(
                        format!(
                            "returnLength() does not support values of type '{}'",
                            other.type_name()
                        ),
                        line,
                        column,
                    )),
                }
            }
            "assert" => {
                if arguments.is_empty()
                    || arguments.len() > 2
                    || (!matches!(arguments[0], Value::Bool(_)) && !arguments[0].is_number())
                {
                    return Err(Diagnostic::new(
                        "assert(condition[, message]) expects a boolean or number condition and an optional string message",
                        line,
                        column,
                    ));
                }
                if arguments.len() == 2 && !matches!(arguments[1], Value::Str(_)) {
                    return Err(Diagnostic::new(
                        "assert(condition[, message]) expects message to be a string",
                        line,
                        column,
                    ));
                }
                let condition = match &arguments[0] {
                    Value::Bool(value) => *value,
                    other => other.as_number(line, column)? != 0.0,
                };
                if !condition {
                    let message = if arguments.len() == 2 {
                        value_to_string(&arguments[1])
                    } else {
                        "Assertion failed".to_string()
                    };
                    return Err(Diagnostic::new(message, line, column));
                }
                Ok(Value::None)
            }
            "raise" => {
                if arguments.len() != 1 || !matches!(arguments[0], Value::Str(_)) {
                    return Err(Diagnostic::new(
                        "raise(message) expects one string",
                        line,
                        column,
                    ));
                }
                Err(
                    Diagnostic::new(value_to_string(&arguments[0]), line, column)
                        .with_code("userRaised"),
                )
            }
            "exceptionInfo" => {
                require_arity(
                    &arguments,
                    0,
                    "exceptionInfo() takes no arguments",
                    line,
                    column,
                )?;
                Ok(Value::Str(self.active_exception_info.clone()))
            }
            "exceptionCode" => {
                require_arity(
                    &arguments,
                    0,
                    "exceptionCode() takes no arguments",
                    line,
                    column,
                )?;
                Ok(Value::Str(self.active_exception_code.clone()))
            }
            "overrideMain" => {
                if !self.setup_in_progress {
                    return Err(Diagnostic::new(
                        "overrideMain() may only be called inside fn setup(){}",
                        line,
                        column,
                    ));
                }
                if arguments.len() != 1 || !matches!(arguments[0], Value::Str(_)) {
                    return Err(Diagnostic::new(
                        "overrideMain() expects exactly one string argument — the name of the global function to use as the program entry point",
                        line,
                        column,
                    ));
                }
                if let Value::Str(name) = &arguments[0] {
                    self.main_override = Some(name.clone());
                }
                Ok(Value::None)
            }
            _ => Err(Diagnostic::new(
                format!("unknown function '{name}'"),
                line,
                column,
            )),
        }
    }

    fn match_pattern(
        &mut self,
        pattern: &Expression,
        value: &Value,
        bindings: &mut Vec<(String, Value)>,
    ) -> Result<bool, Diagnostic> {
        match pattern {
            Expression::Variable { name, .. } => {
                if name == "_" {
                    return Ok(true);
                }
                bindings.push((name.clone(), value.clone()));
                Ok(true)
            }
            Expression::Coerce { expression, .. } => {
                if let Expression::Variable { name, .. } = expression.as_ref() {
                    if name == "_" {
                        return Ok(true);
                    }
                    bindings.push((name.clone(), value.clone()));
                    return Ok(true);
                }
                let pattern_value = self.evaluate(pattern)?;
                Ok(crate::value::values_equal(&pattern_value, value))
            }
            Expression::List(elements) => {
                let Value::List(items) = value else {
                    return Ok(false);
                };
                if items.len() != elements.len() {
                    return Ok(false);
                }
                for (element, item) in elements.iter().zip(items.iter()) {
                    if !self.match_pattern(element, item, bindings)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Expression::Tuple(elements) => {
                let Value::Tuple(items) = value else {
                    return Ok(false);
                };
                if items.len() != elements.len() {
                    return Ok(false);
                }
                for (element, item) in elements.iter().zip(items.iter()) {
                    if !self.match_pattern(element, item, bindings)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            _ => {
                let pattern_value = self.evaluate(pattern)?;
                Ok(crate::value::values_equal(&pattern_value, value))
            }
        }
    }

    fn bind_catch_variable(
        &mut self,
        name: &str,
        message: &str,
        line: i32,
        column: i32,
    ) -> Result<(), Diagnostic> {
        let mut existing: Option<Variable> = None;
        for frame in self.frames.iter().rev() {
            if let Some(variable) = frame.get(name) {
                existing = Some(variable.clone());
                break;
            }
        }
        if let Some(variable) = existing {
            if variable.constant {
                return Err(Diagnostic::new(
                    format!("Cannot bind catch variable '{name}': it is declared as const"),
                    line,
                    column,
                ));
            }
            if variable.type_name != "str" && variable.type_name != "any" {
                return Err(Diagnostic::new(
                    format!(
                        "Cannot bind catch variable '{name}' as 'str': '{name}' is already declared as '{}'",
                        variable.type_name
                    ),
                    line,
                    column,
                ));
            }
            self.assign(name, Value::Str(message.to_string()), line, column)
        } else {
            self.frames.last_mut().expect("frame").insert(
                name.to_string(),
                Variable {
                    type_name: "str".to_string(),
                    value: Value::Str(message.to_string()),
                    constant: false,
                },
            );
            Ok(())
        }
    }

    fn read_line(&self, line: i32, column: i32) -> Result<Value, Diagnostic> {
        let mut text = String::new();
        match std::io::stdin().lock().read_line(&mut text) {
            Ok(0) => Err(Diagnostic::new(
                "input(): end of input while reading stdin",
                line,
                column,
            )),
            Ok(_) => {
                if text.ends_with('\n') {
                    text.pop();
                    if text.ends_with('\r') {
                        text.pop();
                    }
                }
                Ok(Value::Str(text))
            }
            Err(_) => Err(Diagnostic::new(
                "input(): unable to read from stdin",
                line,
                column,
            )),
        }
    }
}

fn require_arity(
    arguments: &[Value],
    expected: usize,
    message: &str,
    line: i32,
    column: i32,
) -> Result<(), Diagnostic> {
    if arguments.len() != expected {
        return Err(Diagnostic::new(message, line, column));
    }
    Ok(())
}

/// `strtod`-style lenient prefix parse used by `intOf`/`floatOf`.
fn parse_loose_double(text: &str) -> Option<f64> {
    let trimmed = text.trim_start();
    if trimmed.is_empty() {
        return None;
    }
    let mut end = trimmed.len();
    while end > 0 {
        if !trimmed.is_char_boundary(end) {
            end -= 1;
            continue;
        }
        if let Ok(value) = trimmed[..end].parse::<f64>() {
            return Some(value);
        }
        end -= 1;
    }
    None
}
