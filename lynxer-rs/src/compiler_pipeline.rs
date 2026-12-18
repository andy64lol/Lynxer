use std::collections::HashMap;

use crate::ast::{Expression, Function, Program, Statement, StatementKind};
use crate::compiler_ir::{
    dump_ir_module, IrBlock, IrFunction, IrInstr, IrModule, IrOp, IrType, IrValue,
};
use crate::compiler_opt::optimize_ir_module;

#[derive(Debug, Clone, Default)]
pub struct CompileOptions {
    pub input_path: String,
    pub output_path: String,
    pub target_arch: String,
    pub emit_ir: bool,
}

#[derive(Debug, Clone)]
pub struct CompileResult {
    pub ok: bool,
    pub error: String,
    pub ir_dump: String,
}

#[derive(Clone)]
struct LoopCtx { break_label: String, continue_label: String }

struct Lowerer {
    module: IrModule,
    locals: HashMap<String, i32>,
    reg_types: HashMap<i32, IrType>,
    next_reg: i32,
    label_counter: i32,
    current: Option<IrFunction>,
    block_index: usize,
    loop_stack: Vec<LoopCtx>,
}

impl Lowerer {
    fn new() -> Self {
        Self {
            module: IrModule::default(),
            locals: HashMap::new(),
            reg_types: HashMap::new(),
            next_reg: 0,
            label_counter: 0,
            current: None,
            block_index: 0,
            loop_stack: Vec::new(),
        }
    }
    fn start_block(&mut self, label: String) {
        if let Some(f) = &mut self.current {
            f.blocks.push(IrBlock { label, instructions: Vec::new() });
            self.block_index = f.blocks.len() - 1;
        }
    }
    fn new_reg(&mut self) -> i32 {
        let r = self.next_reg;
        self.next_reg += 1;
        r
    }
    fn new_label(&mut self, base: &str) -> String {
        let s = format!(".{}.{}", base, self.label_counter);
        self.label_counter += 1;
        s
    }
    fn push(&mut self, ins: IrInstr) {
        if let Some(f) = &mut self.current {
            f.blocks[self.block_index].instructions.push(ins);
        }
    }

    fn lower_expr(&mut self, expr: &Expression) -> Result<IrValue, String> {
        match expr {
            Expression::Int(v) => {
                let r = self.new_reg();
                let mut ins = IrInstr::simple(IrOp::ConstI64);
                ins.dst = Some(r);
                ins.ty = IrType::I64;
                ins.args.push(IrValue::ImmI64(*v));
                self.push(ins);
                self.reg_types.insert(r, IrType::I64);
                Ok(IrValue::reg(r))
            }
            Expression::UInt64(v) => {
                let r = self.new_reg();
                let mut ins = IrInstr::simple(IrOp::ConstI64);
                ins.dst = Some(r);
                ins.ty = IrType::I64;
                ins.args.push(IrValue::ImmI64(*v as i64));
                self.push(ins);
                self.reg_types.insert(r, IrType::I64);
                Ok(IrValue::reg(r))
            }
            Expression::Bool(v) => {
                let r = self.new_reg();
                let mut ins = IrInstr::simple(IrOp::ConstBool);
                ins.dst = Some(r);
                ins.ty = IrType::Bool;
                ins.args.push(IrValue::ImmBool(*v));
                self.push(ins);
                self.reg_types.insert(r, IrType::Bool);
                Ok(IrValue::reg(r))
            }
            Expression::Float(v) => {
                let r = self.new_reg();
                let mut ins = IrInstr::simple(IrOp::ConstF64);
                ins.dst = Some(r);
                ins.ty = IrType::F64;
                ins.args.push(IrValue::ImmF64(*v));
                self.push(ins);
                self.reg_types.insert(r, IrType::F64);
                Ok(IrValue::reg(r))
            }
            Expression::Str(v) => {
                let idx = self.module.add_string(v);
                let r = self.new_reg();
                let mut ins = IrInstr::simple(IrOp::ConstStr);
                ins.dst = Some(r);
                ins.ty = IrType::Ptr;
                ins.string_index = idx;
                self.push(ins);
                self.reg_types.insert(r, IrType::Ptr);
                Ok(IrValue::reg(r))
            }
            Expression::None => {
                let r = self.new_reg();
                let mut ins = IrInstr::simple(IrOp::ConstI64);
                ins.dst = Some(r);
                ins.ty = IrType::Ptr;
                ins.args.push(IrValue::ImmI64(0));
                self.push(ins);
                self.reg_types.insert(r, IrType::Ptr);
                Ok(IrValue::reg(r))
            }
            Expression::Variable { name, .. } => {
                let r = self.locals.get(name).copied().ok_or_else(|| {
                    format!("native compiler: unknown variable '{}' (M1 subset)", name)
                })?;
                Ok(IrValue::reg(r))
            }
            Expression::Binary {
                operation,
                left,
                right,
                ..
            } => {
                let l = self.lower_expr(left)?;
                let rr = self.lower_expr(right)?;
                let (op, ty) = match operation.as_str() {
                    "+" => (IrOp::Add, IrType::I64),
                    "-" => (IrOp::Sub, IrType::I64),
                    "*" => (IrOp::Mul, IrType::I64),
                    "/" => (IrOp::Div, IrType::I64),
                    "%" => (IrOp::Mod, IrType::I64),
                    "==" | "is" => (IrOp::CmpEq, IrType::Bool),
                    "!=" | "isnt" => (IrOp::CmpNe, IrType::Bool),
                    "<" => (IrOp::CmpLt, IrType::Bool),
                    "<=" => (IrOp::CmpLe, IrType::Bool),
                    ">" => (IrOp::CmpGt, IrType::Bool),
                    ">=" => (IrOp::CmpGe, IrType::Bool),
                    _ => {
                        return Err(format!(
                            "native compiler: unsupported binary operator '{}' in M1 lowering",
                            operation
                        ))
                    }
                };
                let r = self.new_reg();
                let mut ins = IrInstr::simple(op);
                ins.dst = Some(r);
                ins.ty = ty;
                ins.args.push(l);
                ins.args.push(rr);
                self.push(ins);
                self.reg_types.insert(r, ty);
                Ok(IrValue::reg(r))
            }
            Expression::Unary {
                operation, operand, ..
            } => {
                let v = self.lower_expr(operand)?;
                if operation == "-" {
                    let r = self.new_reg();
                    let mut ins = IrInstr::simple(IrOp::Neg);
                    ins.dst = Some(r);
                    ins.ty = IrType::I64;
                    ins.args.push(v);
                    self.push(ins);
                    self.reg_types.insert(r, IrType::I64);
                    Ok(IrValue::reg(r))
                } else {
                    Err(format!(
                        "native compiler: unsupported unary operator '{}' in M1 lowering",
                        operation
                    ))
                }
            }
            Expression::Call {
                name, arguments, ..
            } => {
                // Compile-time fold for type size/alignment when arg is string literal.
                if (name == "memoryTypeSize" || name == "memoryTypeAlignment" || name == "sizeOf") && arguments.len() == 1 {
                    if let Expression::Str(sv) = &arguments[0] {
                        let lower = sv.to_lowercase();
                        let sz = |t: &str| -> i64 {
                            match t {
                                "int8"|"uint8"|"char"|"bool"|"byte" => 1,
                                "int16"|"uint16"|"short" => 2,
                                "int32"|"uint32"|"int"|"float"|"float32" => 4,
                                "int64"|"uint64"|"long"|"long long"|"longlong"|"double"|"float64"|"size_t"|"uintptr_t"|"intptr_t"|"void*"|"ptr"|"pointer" => 8,
                                _ => -1,
                            }
                        };
                        let n = sz(&lower);
                        if n >= 0 {
                            let r = self.new_reg();
                            let mut ins = IrInstr::simple(IrOp::ConstI64);
                            ins.dst = Some(r); ins.ty = IrType::I64; ins.args.push(IrValue::ImmI64(n));
                            self.push(ins); self.reg_types.insert(r, IrType::I64);
                            return Ok(IrValue::reg(r));
                        }
                    }
                }
                // expression-position call (e.g. nested) - lower as call returning ptr
                let mut args = Vec::new();
                for a in arguments {
                    args.push(self.lower_expr(a)?);
                }
                let r = self.new_reg();
                let mut ins = IrInstr::simple(IrOp::Call);
                ins.dst = Some(r);
                ins.ty = IrType::I64;
                ins.symbol = name.clone();
                ins.args = args;
                self.push(ins);
                self.reg_types.insert(r, IrType::I64);
                Ok(IrValue::reg(r))
            }
            _ => Err("native compiler: unsupported expression kind in M1 lowering".to_string()),
        }
    }

    fn lower_statement(&mut self, stmt: &Statement) -> Result<(), String> {
        match &stmt.kind {
            StatementKind::Expression(expr) => self.lower_expr_stmt(expr),
            StatementKind::Return(value) => {
                let mut ins = IrInstr::simple(IrOp::Ret);
                if let Some(v) = value {
                    ins.args.push(self.lower_expr(v)?);
                }
                self.push(ins);
                Ok(())
            }
            StatementKind::Declare { name, value, .. } => {
                let v = self.lower_expr(value)?;
                let t = match &v {
                    IrValue::Reg(r) => self.reg_types.get(r).copied().unwrap_or(IrType::I64),
                    IrValue::ImmF64(_) => IrType::F64,
                    IrValue::ImmBool(_) => IrType::Bool,
                    _ => IrType::I64,
                };
                let r = self.new_reg();
                let mut ins = IrInstr::simple(IrOp::Move);
                ins.dst = Some(r);
                ins.ty = t;
                ins.args.push(v);
                self.push(ins);
                self.reg_types.insert(r, t);
                self.locals.insert(name.clone(), r);
                Ok(())
            }
            StatementKind::Assign { name, value } => {
                let v = self.lower_expr(value)?;
                let t = match &v {
                    IrValue::Reg(r) => self.reg_types.get(r).copied().unwrap_or(IrType::I64),
                    IrValue::ImmF64(_) => IrType::F64,
                    IrValue::ImmBool(_) => IrType::Bool,
                    _ => IrType::I64,
                };
                let r = if let Some(existing) = self.locals.get(name).copied() { existing } else { let r=self.new_reg(); self.locals.insert(name.clone(), r); r };
                let mut ins = IrInstr::simple(IrOp::Move);
                ins.dst = Some(r);
                ins.ty = t;
                ins.args.push(v);
                self.push(ins);
                self.reg_types.insert(r, t);
                Ok(())
            }
            StatementKind::If {
                branches,
                else_body,
            } => self.lower_if(branches, else_body),
            StatementKind::While { condition, body } => {
                let cond_l=self.new_label("while.cond"); let body_l=self.new_label("while.body"); let end_l=self.new_label("while.end");
                let mut br=IrInstr::simple(IrOp::Br); br.label=cond_l.clone(); self.push(br);
                self.start_block(cond_l.clone());
                let cond=self.lower_expr(condition)?; let mut cbr=IrInstr::simple(IrOp::CBr); cbr.args.push(cond); cbr.label=body_l.clone(); cbr.label_false=end_l.clone(); self.push(cbr);
                self.start_block(body_l);
                self.loop_stack.push(LoopCtx{break_label:end_l.clone(), continue_label:cond_l.clone()});
                for s in body { self.lower_statement(s)?; }
                self.loop_stack.pop();
                let mut br2=IrInstr::simple(IrOp::Br); br2.label=cond_l; self.push(br2);
                self.start_block(end_l);
                Ok(())
            }
            StatementKind::DoWhile { condition, body } => {
                let body_l=self.new_label("do.body"); let cond_l=self.new_label("do.cond"); let end_l=self.new_label("do.end");
                let mut br=IrInstr::simple(IrOp::Br); br.label=body_l.clone(); self.push(br);
                self.start_block(body_l.clone());
                self.loop_stack.push(LoopCtx{break_label:end_l.clone(), continue_label:cond_l.clone()});
                for s in body { self.lower_statement(s)?; }
                self.loop_stack.pop();
                let mut br2=IrInstr::simple(IrOp::Br); br2.label=cond_l.clone(); self.push(br2);
                self.start_block(cond_l);
                if let Some(c)=condition { let cond=self.lower_expr(c)?; let mut cbr=IrInstr::simple(IrOp::CBr); cbr.args.push(cond); cbr.label=body_l; cbr.label_false=end_l.clone(); self.push(cbr); }
                else { let mut br3=IrInstr::simple(IrOp::Br); br3.label=end_l.clone(); self.push(br3); }
                self.start_block(end_l);
                Ok(())
            }
            StatementKind::Forever { body } => {
                let body_l=self.new_label("forever.body"); let end_l=self.new_label("forever.end");
                let mut br=IrInstr::simple(IrOp::Br); br.label=body_l.clone(); self.push(br);
                self.start_block(body_l.clone());
                self.loop_stack.push(LoopCtx{break_label:end_l.clone(), continue_label:body_l.clone()});
                for s in body { self.lower_statement(s)?; }
                self.loop_stack.pop();
                let mut br2=IrInstr::simple(IrOp::Br); br2.label=body_l; self.push(br2);
                self.start_block(end_l);
                Ok(())
            }
            StatementKind::Iterate { count, body } => {
                let count_v=self.lower_expr(count)?; let counter=self.new_reg();
                let mut zero=IrInstr::simple(IrOp::ConstI64); zero.dst=Some(counter); zero.ty=IrType::I64; zero.args.push(IrValue::ImmI64(0)); self.push(zero); self.reg_types.insert(counter,IrType::I64);
                let cond_l=self.new_label("iter.cond"); let body_l=self.new_label("iter.body"); let step_l=self.new_label("iter.step"); let end_l=self.new_label("iter.end");
                let mut br=IrInstr::simple(IrOp::Br); br.label=cond_l.clone(); self.push(br);
                self.start_block(cond_l.clone());
                let mut cmp=IrInstr::simple(IrOp::CmpLt); cmp.dst=Some(self.new_reg()); cmp.ty=IrType::Bool; cmp.args.push(IrValue::reg(counter)); cmp.args.push(count_v); let cmp_reg=cmp.dst.unwrap(); self.push(cmp); self.reg_types.insert(cmp_reg,IrType::Bool);
                let mut cbr=IrInstr::simple(IrOp::CBr); cbr.args.push(IrValue::reg(cmp_reg)); cbr.label=body_l.clone(); cbr.label_false=end_l.clone(); self.push(cbr);
                self.start_block(body_l);
                self.loop_stack.push(LoopCtx{break_label:end_l.clone(), continue_label:step_l.clone()});
                for s in body { self.lower_statement(s)?; }
                self.loop_stack.pop();
                let mut br2=IrInstr::simple(IrOp::Br); br2.label=step_l.clone(); self.push(br2);
                self.start_block(step_l);
                let one_r=self.new_reg(); let mut one=IrInstr::simple(IrOp::ConstI64); one.dst=Some(one_r); one.ty=IrType::I64; one.args.push(IrValue::ImmI64(1)); self.push(one); self.reg_types.insert(one_r,IrType::I64);
                let nr=self.new_reg(); let mut add=IrInstr::simple(IrOp::Add); add.dst=Some(nr); add.ty=IrType::I64; add.args.push(IrValue::reg(counter)); add.args.push(IrValue::reg(one_r)); self.push(add); self.reg_types.insert(nr,IrType::I64);
                let mut mv=IrInstr::simple(IrOp::Move); mv.dst=Some(counter); mv.ty=IrType::I64; mv.args.push(IrValue::reg(nr)); self.push(mv);
                let mut br3=IrInstr::simple(IrOp::Br); br3.label=cond_l; self.push(br3);
                self.start_block(end_l);
                Ok(())
            }
            StatementKind::RangeFor { name, start, end, body, .. } => {
                let start_v=self.lower_expr(start)?; let end_v=self.lower_expr(end)?;
                let r=self.new_reg(); let mut mv=IrInstr::simple(IrOp::Move); mv.dst=Some(r); mv.ty=IrType::I64; mv.args.push(start_v); self.push(mv); self.reg_types.insert(r,IrType::I64); self.locals.insert(name.clone(), r);
                let cond_l=self.new_label("range.cond"); let body_l=self.new_label("range.body"); let step_l=self.new_label("range.step"); let end_l=self.new_label("range.end");
                let mut br=IrInstr::simple(IrOp::Br); br.label=cond_l.clone(); self.push(br);
                self.start_block(cond_l.clone());
                let mut cmp=IrInstr::simple(IrOp::CmpLe); cmp.dst=Some(self.new_reg()); cmp.ty=IrType::Bool; cmp.args.push(IrValue::reg(r)); cmp.args.push(end_v); let cmp_reg=cmp.dst.unwrap(); self.push(cmp); self.reg_types.insert(cmp_reg,IrType::Bool);
                let mut cbr=IrInstr::simple(IrOp::CBr); cbr.args.push(IrValue::reg(cmp_reg)); cbr.label=body_l.clone(); cbr.label_false=end_l.clone(); self.push(cbr);
                self.start_block(body_l);
                self.loop_stack.push(LoopCtx{break_label:end_l.clone(), continue_label:step_l.clone()});
                for s in body { self.lower_statement(s)?; }
                self.loop_stack.pop();
                let mut br2=IrInstr::simple(IrOp::Br); br2.label=step_l.clone(); self.push(br2);
                self.start_block(step_l);
                let one_r=self.new_reg(); let mut one=IrInstr::simple(IrOp::ConstI64); one.dst=Some(one_r); one.ty=IrType::I64; one.args.push(IrValue::ImmI64(1)); self.push(one); self.reg_types.insert(one_r,IrType::I64);
                let nr=self.new_reg(); let mut add=IrInstr::simple(IrOp::Add); add.dst=Some(nr); add.ty=IrType::I64; add.args.push(IrValue::reg(r)); add.args.push(IrValue::reg(one_r)); self.push(add); self.reg_types.insert(nr,IrType::I64);
                let mut mv2=IrInstr::simple(IrOp::Move); mv2.dst=Some(r); mv2.ty=IrType::I64; mv2.args.push(IrValue::reg(nr)); self.push(mv2);
                let mut br3=IrInstr::simple(IrOp::Br); br3.label=cond_l; self.push(br3);
                self.start_block(end_l);
                Ok(())
            }
            StatementKind::For { initializer, condition, update, body } => {
                self.lower_statement(initializer)?;
                let cond_l=self.new_label("for.cond"); let body_l=self.new_label("for.body"); let step_l=self.new_label("for.step"); let end_l=self.new_label("for.end");
                let mut br=IrInstr::simple(IrOp::Br); br.label=cond_l.clone(); self.push(br);
                self.start_block(cond_l.clone());
                let cond=self.lower_expr(condition)?; let mut cbr=IrInstr::simple(IrOp::CBr); cbr.args.push(cond); cbr.label=body_l.clone(); cbr.label_false=end_l.clone(); self.push(cbr);
                self.start_block(body_l);
                self.loop_stack.push(LoopCtx{break_label:end_l.clone(), continue_label:step_l.clone()});
                for s in body { self.lower_statement(s)?; }
                self.loop_stack.pop();
                let mut br2=IrInstr::simple(IrOp::Br); br2.label=step_l.clone(); self.push(br2);
                self.start_block(step_l);
                self.lower_statement(update)?;
                let mut br3=IrInstr::simple(IrOp::Br); br3.label=cond_l; self.push(br3);
                self.start_block(end_l);
                Ok(())
            }
            StatementKind::Break => {
                if let Some(ctx)=self.loop_stack.last() { let mut br=IrInstr::simple(IrOp::Br); br.label=ctx.break_label.clone(); self.push(br); let lbl = self.new_label("after_break"); self.start_block(lbl); Ok(()) }
                else { Err("native compiler: break outside loop".to_string()) }
            }
            StatementKind::Continue => {
                if let Some(ctx)=self.loop_stack.last() { let mut br=IrInstr::simple(IrOp::Br); br.label=ctx.continue_label.clone(); self.push(br); let lbl = self.new_label("after_continue"); self.start_block(lbl); Ok(()) }
                else { Err("native compiler: continue outside loop".to_string()) }
            }
            StatementKind::NestedFunction(_) => Ok(()),
            _ => Err("native compiler: unsupported statement kind in M1 lowering".to_string()),
        }
    }

    fn lower_expr_stmt(&mut self, expr: &Expression) -> Result<(), String> {
        if let Expression::Call {
            name, arguments, ..
        } = expr
        {
            if name == "print" || name == "println" {
                for a in arguments {
                    let v = self.lower_expr(a)?;
                    let t = match &v {
                        IrValue::Reg(r) => self.reg_types.get(r).copied().unwrap_or(IrType::Ptr),
                        IrValue::ImmI64(_) => IrType::I64,
                        IrValue::ImmBool(_) => IrType::Bool,
                        IrValue::ImmF64(_) => IrType::F64,
                        IrValue::Null => IrType::Ptr,
                    };
                    let mut ins = IrInstr::simple(IrOp::Call);
                    ins.symbol = match t {
                        IrType::I64 => "lynx_rt_print_i64".to_string(),
                        IrType::Bool => "lynx_rt_print_bool".to_string(),
                        _ => "lynx_rt_print_value".to_string(),
                    };
                    ins.args.push(v);
                    self.push(ins);
                }
                if name == "println" {
                    let ins = IrInstr {
                        symbol: "lynx_rt_print_newline".to_string(),
                        ..IrInstr::simple(IrOp::Call)
                    };
                    self.push(ins);
                }
                return Ok(());
            }
            let mut args = Vec::new();
            for a in arguments {
                args.push(self.lower_expr(a)?);
            }
            let mut ins = IrInstr::simple(IrOp::Call);
            ins.symbol = name.clone();
            ins.args = args;
            self.push(ins);
            return Ok(());
        }
        self.lower_expr(expr)?;
        Ok(())
    }

    fn lower_if(
        &mut self,
        branches: &[(Expression, Vec<Statement>)],
        else_body: &Option<Vec<Statement>>,
    ) -> Result<(), String> {
        if branches.is_empty() {
            return Ok(());
        }
        // Match C++ label allocation order for parity.
        let then_label = self.new_label("then");
        let else_label = self.new_label("else");
        let end_label = self.new_label("endif");
        let has_else = else_body.is_some() || branches.len() > 1;
        let cond = self.lower_expr(&branches[0].0)?;
        let mut cbr = IrInstr::simple(IrOp::CBr);
        cbr.args.push(cond);
        cbr.label = then_label.clone();
        cbr.label_false = if has_else {
            else_label.clone()
        } else {
            end_label.clone()
        };
        self.push(cbr);

        // then
        if let Some(f) = &mut self.current {
            f.blocks.push(IrBlock {
                label: then_label,
                instructions: Vec::new(),
            });
            self.block_index = f.blocks.len() - 1;
        }
        for s in &branches[0].1 {
            self.lower_statement(s)?;
        }
        let needs_br = self
            .current
            .as_ref()
            .and_then(|f| f.blocks[self.block_index].instructions.last())
            .map(|i| !matches!(i.op, IrOp::Ret | IrOp::Br))
            .unwrap_or(true);
        if needs_br {
            let mut br = IrInstr::simple(IrOp::Br);
            br.label = end_label.clone();
            self.push(br);
        }

        if has_else {
            if let Some(f) = &mut self.current {
                f.blocks.push(IrBlock {
                    label: else_label.clone(),
                    instructions: Vec::new(),
                });
                self.block_index = f.blocks.len() - 1;
            }
            if branches.len() > 1 {
                // lower remaining branches as nested if in else block
                let rest_branches = branches[1..].to_vec();
                self.lower_if(&rest_branches, else_body)?;
            } else if let Some(body) = else_body {
                for s in body {
                    self.lower_statement(s)?;
                }
            }
            let needs_br = self
                .current
                .as_ref()
                .and_then(|f| f.blocks[self.block_index].instructions.last())
                .map(|i| !matches!(i.op, IrOp::Ret | IrOp::Br))
                .unwrap_or(true);
            if needs_br {
                let mut br = IrInstr::simple(IrOp::Br);
                br.label = end_label.clone();
                self.push(br);
            }
        }

        if let Some(f) = &mut self.current {
            f.blocks.push(IrBlock {
                label: end_label,
                instructions: Vec::new(),
            });
            self.block_index = f.blocks.len() - 1;
        }
        Ok(())
    }

    fn lower_function(&mut self, function: &Function) -> Result<IrFunction, String> {
        let return_type = match function.return_type.as_deref() {
            Some("int") | Some("i64") => IrType::I64,
            Some("float") => IrType::F64,
            Some("bool") | Some("bit") | Some("numBool") => IrType::Bool,
            Some("str") | Some("any") | None => IrType::Ptr,
            _ => IrType::Void,
        };
        let mut ir_fn = IrFunction {
            name: function.name.clone(),
            params: Vec::new(),
            return_type,
            blocks: vec![IrBlock {
                label: "entry".into(),
                instructions: Vec::new(),
            }],
            next_register: 0,
        };
        self.locals.clear();
        self.next_reg = 0;
        self.label_counter = 0;
        self.block_index = 0;
        for p in &function.parameters {
            let t = match p.type_name.as_str() {
                "int" | "i64" => IrType::I64,
                "float" => IrType::F64,
                "bool" | "bit" | "numBool" => IrType::Bool,
                _ => IrType::Ptr,
            };
            ir_fn.params.push(t);
            let r = self.next_reg;
            self.next_reg += 1;
            self.reg_types.insert(r, t);
            self.locals.insert(p.name.clone(), r);
        }
        self.current = Some(ir_fn);
        for s in &function.statements {
            self.lower_statement(s)?;
        }
        // ensure ret
        let needs_ret = self
            .current
            .as_ref()
            .and_then(|f| f.blocks[self.block_index].instructions.last())
            .map(|i| i.op != IrOp::Ret)
            .unwrap_or(true);
        if needs_ret {
            self.push(IrInstr::simple(IrOp::Ret));
        }
        let mut f = self.current.take().unwrap();
        f.next_register = self.next_reg;
        Ok(f)
    }
}

fn sem_expr(
    expr: &Expression,
    scopes: &[std::collections::HashMap<String, bool>],
    funcs: &std::collections::HashMap<String, Function>,
) -> Result<(), String> {
    let declared = |n: &str| scopes.iter().rev().any(|s| s.contains_key(n));
    match expr {
        Expression::Int(_)
        | Expression::UInt64(_)
        | Expression::Bool(_)
        | Expression::Float(_)
        | Expression::Str(_)
        | Expression::None => Ok(()),
        Expression::Variable { name, .. } => {
            if !declared(name) {
                return Err(format!(
                    "native compiler: unknown variable '{}' (semantic analysis)",
                    name
                ));
            }
            Ok(())
        }
        Expression::Binary { left, right, .. } => {
            sem_expr(left, scopes, funcs)?;
            sem_expr(right, scopes, funcs)
        }
        Expression::Unary { operand, .. } => sem_expr(operand, scopes, funcs),
        Expression::Call {
            name, arguments, ..
        } => {
            for a in arguments {
                sem_expr(a, scopes, funcs)?;
            }
            if let Some(f) = funcs.get(name) {
                if arguments.len() != f.parameters.len() {
                    return Err(format!(
                        "native compiler: function '{}' expects {} argument(s), got {}",
                        name,
                        f.parameters.len(),
                        arguments.len()
                    ));
                }
            }
            if (name == "print" || name == "println") && arguments.is_empty() {
                return Err(format!(
                    "native compiler: '{}' expects at least 1 argument",
                    name
                ));
            }
            Ok(())
        }
        _ => Err("native compiler: unsupported expression kind in native compilation".to_string()),
    }
}

fn sem_stmt(
    stmt: &Statement,
    scopes: &mut Vec<std::collections::HashMap<String, bool>>,
    funcs: &std::collections::HashMap<String, Function>,
    loop_depth: i32,
) -> Result<(), String> {
    match &stmt.kind {
        StatementKind::Declare { name, value, .. } => {
            sem_expr(value, scopes, funcs)?;
            if let Some(s) = scopes.last_mut() {
                s.insert(name.clone(), true);
            }
            Ok(())
        }
        StatementKind::Assign { name, value } => {
            let declared = scopes.iter().rev().any(|s| s.contains_key(name));
            if !declared {
                return Err(format!(
                    "native compiler: assignment to undeclared variable '{}' (semantic analysis)",
                    name
                ));
            }
            sem_expr(value, scopes, funcs)
        }
        StatementKind::Return(value) => {
            if let Some(v) = value {
                sem_expr(v, scopes, funcs)?;
            }
            Ok(())
        }
        StatementKind::Expression(expr) => sem_expr(expr, scopes, funcs),
        StatementKind::If {
            branches,
            else_body,
        } => {
            for (cond, body) in branches {
                sem_expr(cond, scopes, funcs)?;
                scopes.push(std::collections::HashMap::new());
                for s in body {
                    sem_stmt(s, scopes, funcs, loop_depth)?;
                }
                scopes.pop();
            }
            if let Some(body) = else_body {
                scopes.push(std::collections::HashMap::new());
                for s in body {
                    sem_stmt(s, scopes, funcs, loop_depth)?;
                }
                scopes.pop();
            }
            Ok(())
        }
        StatementKind::NestedFunction(_) => Ok(()),
        StatementKind::While { condition, body } => {
            sem_expr(condition, scopes, funcs)?;
            scopes.push(std::collections::HashMap::new());
            for s in body { sem_stmt(s, scopes, funcs, loop_depth+1)?; }
            scopes.pop(); Ok(())
        }
        StatementKind::DoWhile { condition, body } => {
            scopes.push(std::collections::HashMap::new());
            for s in body { sem_stmt(s, scopes, funcs, loop_depth+1)?; }
            scopes.pop();
            if let Some(c)=condition { sem_expr(c, scopes, funcs)?; }
            Ok(())
        }
        StatementKind::Forever { body } => {
            scopes.push(std::collections::HashMap::new());
            for s in body { sem_stmt(s, scopes, funcs, loop_depth+1)?; }
            scopes.pop(); Ok(())
        }
        StatementKind::Iterate { count, body } => {
            sem_expr(count, scopes, funcs)?;
            scopes.push(std::collections::HashMap::new());
            for s in body { sem_stmt(s, scopes, funcs, loop_depth+1)?; }
            scopes.pop(); Ok(())
        }
        StatementKind::RangeFor { name, start, end, step, body, .. } => {
            sem_expr(start, scopes, funcs)?; sem_expr(end, scopes, funcs)?;
            if let Some(st)=step { sem_expr(st, scopes, funcs)?; }
            scopes.push(std::collections::HashMap::new());
            scopes.last_mut().unwrap().insert(name.clone(), true);
            for s in body { sem_stmt(s, scopes, funcs, loop_depth+1)?; }
            scopes.pop(); Ok(())
        }
        StatementKind::For { initializer, condition, update, body } => {
            scopes.push(std::collections::HashMap::new());
            sem_stmt(initializer, scopes, funcs, loop_depth)?;
            sem_expr(condition, scopes, funcs)?;
            for s in body { sem_stmt(s, scopes, funcs, loop_depth+1)?; }
            sem_stmt(update, scopes, funcs, loop_depth)?;
            scopes.pop(); Ok(())
        }
        StatementKind::Break | StatementKind::Continue => {
            if loop_depth <= 0 { return Err("native compiler: loop control statement outside of loop".to_string()); }
            Ok(())
        },
        StatementKind::Import { .. } => {
            Err("native compiler: import is not supported in native compilation yet".to_string())
        }
        _ => Err("native compiler: unsupported statement kind in native compilation".to_string()),
    }
}

fn analyze_function_semantics(
    func: &Function,
    funcs: &std::collections::HashMap<String, Function>,
) -> Result<(), String> {
    let mut scopes: Vec<std::collections::HashMap<String, bool>> =
        vec![std::collections::HashMap::new()];
    let mut seen = std::collections::HashSet::new();
    for p in &func.parameters {
        if !seen.insert(p.name.clone()) {
            return Err(format!(
                "native compiler: duplicate parameter '{}' in function '{}'",
                p.name, func.name
            ));
        }
        scopes.last_mut().unwrap().insert(p.name.clone(), true);
    }
    for s in &func.statements {
        sem_stmt(s, &mut scopes, funcs, 0)?;
    }
    Ok(())
}

fn analyze_program_semantics(program: &Program) -> Result<(), String> {
    if program.functions.is_empty() {
        return Err("native compiler: no functions to compile".to_string());
    }
    if !program.functions.contains_key("main") {
        return Err("native compiler: missing entry function 'main'".to_string());
    }
    let mut names: Vec<String> = program.functions.keys().cloned().collect();
    names.sort();
    for name in names {
        analyze_function_semantics(&program.functions[&name], &program.functions)?;
    }
    Ok(())
}

pub fn lower_program_to_ir(program: &Program) -> Result<IrModule, String> {
    analyze_program_semantics(program)?;
    let mut lowerer = Lowerer::new();
    lowerer.module.entry = if program.functions.contains_key("main") {
        "main".to_string()
    } else {
        program
            .function_order
            .first()
            .cloned()
            .unwrap_or_else(|| "main".to_string())
    };
    let mut names: Vec<String> = program.functions.keys().cloned().collect();
    names.sort();
    for name in names {
        if let Some(func) = program.functions.get(&name) {
            let ir_fn = lowerer.lower_function(func)?;
            lowerer.module.functions.push(ir_fn);
        }
    }
    optimize_ir_module(&mut lowerer.module);
    Ok(lowerer.module)
}

pub fn emit_ir_from_source(path: &str, source: &str) -> CompileResult {
    let report = match crate::parse_source_from(source, std::path::Path::new(path)) {
        Ok(r) => r,
        Err(e) => {
            return CompileResult {
                ok: false,
                error: crate::error::render_error(path, source, &e),
                ir_dump: String::new(),
            }
        }
    };
    match lower_program_to_ir(&report.program) {
        Ok(module) => CompileResult {
            ok: true,
            error: String::new(),
            ir_dump: dump_ir_module(&module),
        },
        Err(e) => CompileResult {
            ok: false,
            error: e,
            ir_dump: String::new(),
        },
    }
}

pub fn compile_native_from_source(path: &str, source: &str, output_path: &str) -> CompileResult {
    compile_native_from_source_with_options(
        path,
        source,
        &CompileOptions {
            input_path: path.to_string(),
            output_path: output_path.to_string(),
            target_arch: String::new(),
            emit_ir: false,
        },
    )
}

pub fn compile_native_from_source_with_options(
    path: &str,
    source: &str,
    options: &CompileOptions,
) -> CompileResult {
    let report = match crate::parse_source_from(source, std::path::Path::new(path)) {
        Ok(r) => r,
        Err(e) => {
            return CompileResult {
                ok: false,
                error: crate::error::render_error(path, source, &e),
                ir_dump: String::new(),
            }
        }
    };
    match lower_program_to_ir(&report.program) {
        Ok(module) => {
            let ir_dump = dump_ir_module(&module);
            let output_path = if options.output_path.is_empty() {
                "a.out"
            } else {
                options.output_path.as_str()
            };
            let mut target = options.target_arch.clone();
            if target.is_empty() {
                target = if cfg!(all(windows, target_arch = "aarch64")) {
                    "windows-arm64".to_string()
                } else if cfg!(windows) {
                    "windows-x64".to_string()
                } else if cfg!(target_arch = "aarch64") {
                    "aarch64".to_string()
                } else {
                    "x86_64".to_string()
                };
            }
            let (ok, error) = if target == "x86_64" || target == "amd64" {
                let cg = crate::compiler_codegen_x86_64::emit_x86_64_elf(&module, output_path);
                (cg.ok, cg.error)
            } else if target == "aarch64" || target == "arm64" {
                let cg = crate::compiler_codegen_aarch64::emit_aarch64_elf(&module, output_path);
                (cg.ok, cg.error)
            } else if target == "windows-x64" || target == "x86_64-windows" || target == "win64" {
                let cg = crate::compiler_codegen_win_x86_64::emit_win_x64_pe(&module, output_path);
                (cg.ok, cg.error)
            } else if target == "windows-arm64" || target == "aarch64-windows" {
                let cg =
                    crate::compiler_codegen_win_aarch64::emit_win_aarch64_pe(&module, output_path);
                (cg.ok, cg.error)
            } else {
                (false, format!("native compiler: unsupported target arch '{}' (supported: x86_64, aarch64, windows-x64, windows-arm64)", target))
            };
            if !ok {
                return CompileResult {
                    ok: false,
                    error,
                    ir_dump,
                };
            }
            CompileResult {
                ok: true,
                error: String::new(),
                ir_dump,
            }
        }
        Err(e) => CompileResult {
            ok: false,
            error: e,
            ir_dump: String::new(),
        },
    }
}
