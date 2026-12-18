use std::fmt::Write as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrType {
    Void,
    I64,
    F64,
    Bool,
    Ptr,
}

impl IrType {
    pub fn name(self) -> &'static str {
        match self {
            IrType::Void => "void",
            IrType::I64 => "i64",
            IrType::F64 => "f64",
            IrType::Bool => "bool",
            IrType::Ptr => "ptr",
        }
    }
}

#[derive(Debug, Clone)]
pub enum IrValue {
    Reg(i32),
    ImmI64(i64),
    ImmF64(f64),
    ImmBool(bool),
    Null,
}

impl IrValue {
    pub fn reg(id: i32) -> Self {
        IrValue::Reg(id)
    }
    pub fn name(&self) -> String {
        match self {
            IrValue::Reg(r) => format!("%r{r}"),
            IrValue::ImmI64(v) => v.to_string(),
            IrValue::ImmF64(v) => {
                let mut s = v.to_string();
                if !s.contains('.') && !s.contains('e') && !s.contains('E') {
                    s.push_str(".0");
                }
                s
            }
            IrValue::ImmBool(v) => {
                if *v {
                    "true".into()
                } else {
                    "false".into()
                }
            }
            IrValue::Null => "null".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrOp {
    ConstI64,
    ConstF64,
    ConstBool,
    ConstStr,
    Move,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Neg,
    CmpEq,
    CmpNe,
    CmpLt,
    CmpLe,
    CmpGt,
    CmpGe,
    Call,
    Ret,
    Br,
    CBr,
}

impl IrOp {
    pub fn name(self) -> &'static str {
        match self {
            IrOp::ConstI64 => "const.i64",
            IrOp::ConstF64 => "const.f64",
            IrOp::ConstBool => "const.bool",
            IrOp::ConstStr => "const.str",
            IrOp::Move => "move",
            IrOp::Add => "add",
            IrOp::Sub => "sub",
            IrOp::Mul => "mul",
            IrOp::Div => "div",
            IrOp::Mod => "mod",
            IrOp::Neg => "neg",
            IrOp::CmpEq => "cmp.eq",
            IrOp::CmpNe => "cmp.ne",
            IrOp::CmpLt => "cmp.lt",
            IrOp::CmpLe => "cmp.le",
            IrOp::CmpGt => "cmp.gt",
            IrOp::CmpGe => "cmp.ge",
            IrOp::Call => "call",
            IrOp::Ret => "ret",
            IrOp::Br => "br",
            IrOp::CBr => "cbr",
        }
    }
}

#[derive(Debug, Clone)]
pub struct IrInstr {
    pub op: IrOp,
    pub dst: Option<i32>,
    pub args: Vec<IrValue>,
    pub symbol: String,
    pub label: String,
    pub label_false: String,
    pub string_index: i32,
    pub ty: IrType,
    pub line: i32,
}

impl IrInstr {
    pub fn simple(op: IrOp) -> Self {
        Self {
            op,
            dst: None,
            args: Vec::new(),
            symbol: String::new(),
            label: String::new(),
            label_false: String::new(),
            string_index: -1,
            ty: IrType::Void,
            line: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct IrBlock {
    pub label: String,
    pub instructions: Vec<IrInstr>,
}

#[derive(Debug, Clone)]
pub struct IrFunction {
    pub name: String,
    pub params: Vec<IrType>,
    pub return_type: IrType,
    pub blocks: Vec<IrBlock>,
    pub next_register: i32,
}

#[derive(Debug, Clone, Default)]
pub struct IrModule {
    pub strings: Vec<String>,
    pub functions: Vec<IrFunction>,
    pub entry: String,
}

impl IrModule {
    pub fn add_string(&mut self, value: &str) -> i32 {
        if let Some(i) = self.strings.iter().position(|s| s == value) {
            return i as i32;
        }
        self.strings.push(value.to_string());
        (self.strings.len() - 1) as i32
    }
}

fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out
}

pub fn dump_ir_module(module: &IrModule) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "; lynxer-ir");
    let _ = writeln!(out, "entry @{}", module.entry);
    for (i, s) in module.strings.iter().enumerate() {
        let _ = writeln!(out, "str.{} = \"{}\"", i, escape(s));
    }
    for f in &module.functions {
        out.push('\n');
        let _ = write!(out, "fn @{}(", f.name);
        for (i, p) in f.params.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(p.name());
        }
        let _ = writeln!(out, ") -> {} {{", f.return_type.name());
        for b in &f.blocks {
            let _ = writeln!(out, "{}:", b.label);
            for ins in &b.instructions {
                out.push_str("  ");
                if let Some(dst) = ins.dst {
                    let _ = write!(out, "%r{} = ", dst);
                }
                out.push_str(ins.op.name());
                if ins.op == IrOp::ConstStr {
                    let _ = write!(out, " str.{}", ins.string_index);
                }
                if !ins.symbol.is_empty() {
                    let _ = write!(out, " @{}", ins.symbol);
                }
                for a in &ins.args {
                    out.push(' ');
                    out.push_str(&a.name());
                }
                if !ins.label.is_empty() {
                    let _ = write!(out, " {}", ins.label);
                }
                if !ins.label_false.is_empty() {
                    let _ = write!(out, " else {}", ins.label_false);
                }
                if ins.line > 0 {
                    let _ = write!(out, "  ; line {}", ins.line);
                }
                out.push('\n');
            }
        }
        out.push_str("}\n");
    }
    out
}
