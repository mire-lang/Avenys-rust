pub mod codegen;
pub mod inline;
pub mod lower;
pub mod monomorphize;
pub mod optimize;

use crate::parser::ast::DataType;
use std::collections::HashMap;

const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x100000001b3;

fn fnv_hash(bytes: &[u8]) -> u64 {
    let mut state = FNV_OFFSET_BASIS;
    for &b in bytes {
        state = state.wrapping_mul(FNV_PRIME) ^ (b as u64);
    }
    state
}

fn hash_const(c: &MirConst, buf: &mut Vec<u8>) {
    match c {
        MirConst::Int(v) => {
            buf.push(0);
            buf.extend_from_slice(&v.to_le_bytes());
        }
        MirConst::Float(v) => {
            buf.push(1);
            buf.extend_from_slice(&v.to_bits().to_le_bytes());
        }
        MirConst::Bool(v) => {
            buf.push(2);
            buf.push(*v as u8);
        }
        MirConst::Char(v) => {
            buf.push(3);
            buf.extend_from_slice(&(*v as u32).to_le_bytes());
        }
        MirConst::Str(v) => {
            buf.push(4);
            buf.extend_from_slice(v.as_bytes());
        }
        MirConst::None => buf.push(5),
        MirConst::Struct { fields, .. } => {
            buf.push(6);
            for f in fields {
                hash_const(f, buf);
            }
        }
        MirConst::Zero { .. } => {
            buf.push(7);
        }
    }
}

fn hash_data_type(dt: &DataType, buf: &mut Vec<u8>) {
    buf.extend_from_slice(format!("{:?}", dt).as_bytes());
}

fn hash_value(value: &MirValue, buf: &mut Vec<u8>) {
    match value {
        MirValue::Const(c) => {
            buf.push(0);
            match c {
                MirConst::Int(v) => {
                    buf.push(0);
                    buf.extend_from_slice(&v.to_le_bytes());
                }
                MirConst::Float(v) => {
                    buf.push(1);
                    buf.extend_from_slice(&v.to_bits().to_le_bytes());
                }
                MirConst::Bool(v) => {
                    buf.push(2);
                    buf.push(*v as u8);
                }
                MirConst::Char(v) => {
                    buf.push(3);
                    buf.extend_from_slice(&(*v as u32).to_le_bytes());
                }
                MirConst::Str(v) => {
                    buf.push(4);
                    buf.extend_from_slice(v.as_bytes());
                }
                MirConst::None => buf.push(5),
                MirConst::Struct { fields, .. } => {
                    buf.push(6);
                    for f in fields {
                        hash_const(f, buf);
                    }
                }
                MirConst::Zero { .. } => {
                    buf.push(7);
                }
            }
        }
        MirValue::Temp(id) => {
            buf.push(1);
            buf.extend_from_slice(&id.to_le_bytes());
        }
        MirValue::Param(name) => {
            buf.push(2);
            buf.extend_from_slice(name.as_bytes());
        }
        MirValue::Global(name) => {
            buf.push(3);
            buf.extend_from_slice(name.as_bytes());
        }
        MirValue::EnvPtr => {
            buf.push(4);
        }
        MirValue::FunctionRef { name, env } => {
            buf.push(5);
            buf.extend_from_slice(name.as_bytes());
            hash_value(env, buf);
        }
    }
}

fn hash_op(op: &MirOp, buf: &mut Vec<u8>) {
    match op {
        MirOp::Alloca(ty) => {
            buf.push(0);
            hash_data_type(&ty.data_type, buf);
        }
        MirOp::Load(v, ty) => {
            buf.push(1);
            hash_value(v, buf);
            hash_data_type(&ty.data_type, buf);
        }
        MirOp::Store(d, s) => {
            buf.push(2);
            hash_value(d, buf);
            hash_value(s, buf);
        }
        MirOp::Add(l, r) => {
            buf.push(3);
            hash_value(l, buf);
            hash_value(r, buf);
        }
        MirOp::Sub(l, r) => {
            buf.push(4);
            hash_value(l, buf);
            hash_value(r, buf);
        }
        MirOp::Mul(l, r) => {
            buf.push(5);
            hash_value(l, buf);
            hash_value(r, buf);
        }
        MirOp::SDiv(l, r) => {
            buf.push(6);
            hash_value(l, buf);
            hash_value(r, buf);
        }
        MirOp::SRem(l, r) => {
            buf.push(7);
            hash_value(l, buf);
            hash_value(r, buf);
        }
        MirOp::Shl(l, r) => {
            buf.push(8);
            hash_value(l, buf);
            hash_value(r, buf);
        }
        MirOp::Shr(l, r) => {
            buf.push(25);
            hash_value(l, buf);
            hash_value(r, buf);
        }
        MirOp::And(l, r) => {
            buf.push(9);
            hash_value(l, buf);
            hash_value(r, buf);
        }
        MirOp::Or(l, r) => {
            buf.push(10);
            hash_value(l, buf);
            hash_value(r, buf);
        }
        MirOp::Xor(l, r) => {
            buf.push(26);
            hash_value(l, buf);
            hash_value(r, buf);
        }
        MirOp::BitAnd(l, r) => {
            buf.push(27);
            hash_value(l, buf);
            hash_value(r, buf);
        }
        MirOp::BitOr(l, r) => {
            buf.push(28);
            hash_value(l, buf);
            hash_value(r, buf);
        }
        MirOp::ICmp(cmp, l, r) => {
            buf.push(11);
            buf.push(cmp.discriminant());
            hash_value(l, buf);
            hash_value(r, buf);
        }
        MirOp::FCmp(cmp, l, r) => {
            buf.push(12);
            buf.push(cmp.discriminant());
            hash_value(l, buf);
            hash_value(r, buf);
        }
        MirOp::Call(callee, args, ret) => {
            buf.push(13);
            hash_value(callee, buf);
            for a in args {
                hash_value(a, buf);
            }
            hash_data_type(&ret.data_type, buf);
        }
        MirOp::Gep(base, indices, name) => {
            buf.push(14);
            hash_value(base, buf);
            for i in indices {
                hash_value(i, buf);
            }
            buf.extend_from_slice(name.as_bytes());
        }
        MirOp::PtrToInt(v, ty) => {
            buf.push(15);
            hash_value(v, buf);
            hash_data_type(&ty.data_type, buf);
        }
        MirOp::IntToPtr(v, ty) => {
            buf.push(16);
            hash_value(v, buf);
            hash_data_type(&ty.data_type, buf);
        }
        MirOp::BitCast(v, ty) => {
            buf.push(17);
            hash_value(v, buf);
            hash_data_type(&ty.data_type, buf);
        }
        MirOp::ZExt(v, ty) => {
            buf.push(18);
            hash_value(v, buf);
            hash_data_type(&ty.data_type, buf);
        }
        MirOp::Trunc(v, ty) => {
            buf.push(19);
            hash_value(v, buf);
            hash_data_type(&ty.data_type, buf);
        }
        MirOp::Sitofp(v, ty) => {
            buf.push(20);
            hash_value(v, buf);
            hash_data_type(&ty.data_type, buf);
        }
        MirOp::Fptosi(v, ty) => {
            buf.push(21);
            hash_value(v, buf);
            hash_data_type(&ty.data_type, buf);
        }
        MirOp::SExt(v, ty) => {
            buf.push(23);
            hash_value(v, buf);
            hash_data_type(&ty.data_type, buf);
        }
        MirOp::Fptrunc(v, ty) => {
            buf.push(24);
            hash_value(v, buf);
            hash_data_type(&ty.data_type, buf);
        }
        MirOp::Fpext(v, ty) => {
            buf.push(25);
            hash_value(v, buf);
            hash_data_type(&ty.data_type, buf);
        }
        MirOp::Phi(pairs, ty) => {
            buf.push(22);
            for (v, bb) in pairs {
                hash_value(v, buf);
                buf.extend_from_slice(&bb.to_le_bytes());
            }
            hash_data_type(&ty.data_type, buf);
        }
        MirOp::Select(c, t, f) => {
            buf.push(23);
            hash_value(c, buf);
            hash_value(t, buf);
            hash_value(f, buf);
        }
        MirOp::Copy(v) => {
            buf.push(24);
            hash_value(v, buf);
        }
        MirOp::ExtractValue(agg, val, indices) => {
            buf.push(25);
            hash_value(agg, buf);
            hash_value(val, buf);
            for idx in indices {
                buf.extend_from_slice(&idx.to_le_bytes());
            }
        }
        MirOp::InsertValue(agg, val, indices) => {
            buf.push(26);
            hash_value(agg, buf);
            hash_value(val, buf);
            for idx in indices {
                buf.extend_from_slice(&idx.to_le_bytes());
            }
        }
        MirOp::Drop(v, ownership) => {
            buf.push(29);
            hash_value(v, buf);
            buf.push(match ownership {
                Ownership::ManagedString => 0,
                Ownership::List => 1,
                Ownership::Dict => 2,
                Ownership::Box => 5,
                Ownership::Atomic => 6,
                Ownership::Borrowed => 3,
                Ownership::None => 4,
                Ownership::VectorOfStrings => 7,
            });
        }
        MirOp::Concat(vals) => {
            buf.push(30);
            for v in vals {
                hash_value(v, buf);
            }
        }
        MirOp::UnwindPush { scope } => {
            buf.push(31);
            buf.extend_from_slice(&scope.to_le_bytes());
        }
        MirOp::UnwindPop => {
            buf.push(32);
        }
        MirOp::UnwindPopAll { count } => {
            buf.push(33);
            buf.extend_from_slice(&count.to_le_bytes());
        }
    }
}

#[derive(Debug, Clone)]
pub struct MirProgram {
    pub functions: Vec<MirFunction>,
    pub entry_point: Option<String>,
    pub extern_functions: Vec<MirExternFunction>,
    pub extern_libs: Vec<(String, String)>,
    pub struct_types: HashMap<String, Vec<(String, DataType)>>,
    /// Module-level `set`/`let` bindings lowered as globals (name -> type).
    pub globals: HashMap<String, DataType>,
    /// The callbacks that cross the boundary with C.
    pub c_trampolines: Vec<MirCTrampoline>,
}

/// A callback that C calls back into.
///
/// C holds a plain function pointer, and a function pointer carries no
/// environment: the trampoline is the bridge. It has the signature C expects
/// and calls the function of Mire with an empty environment.
#[derive(Debug, Clone)]
pub struct MirCTrampoline {
    /// The symbol of the trampoline, as C sees it.
    pub symbol: String,
    /// The function of Mire the trampoline calls.
    pub target: String,
    /// The arguments C calls the callback with.
    pub params: Vec<DataType>,
    /// The answer the callback gives back.
    pub return_type: DataType,
}

#[derive(Debug, Clone)]
pub struct MirExternFunction {
    pub name: String,
    pub lib_name: String,
    pub params: Vec<DataType>,
    pub return_type: DataType,
}

#[derive(Debug, Clone)]
pub struct MirFunction {
    pub name: String,
    pub params: Vec<MirParam>,
    pub ret_type: DataType,
    pub blocks: Vec<MirBlock>,
    pub body_hash: u64,
    pub noinline: bool,
    /// The scopes of this function that own values, with what each one owns.
    ///
    /// The list is what the drop glue of an unwinding panic is made of: a
    /// scope registers its values with the runtime when it opens, and the
    /// runtime releases them if a panic travels through the scope.
    pub unwind_scopes: Vec<MirUnwindScope>,
}

/// One scope of a function, and the values it owns.
///
/// The values are the slots they live in: the slot of a local is where the
/// value is *now*, so a release that reads the slot releases what the scope
/// holds at the moment the panic happens and not what it held when it
/// opened.
#[derive(Debug, Clone)]
pub struct MirUnwindScope {
    /// The scope's number, unique inside its function.
    pub id: usize,
    /// The locals the scope owns: the slot's temporary and its type.
    pub locals: Vec<(usize, DataType)>,
}

#[derive(Debug, Clone)]
pub struct MirParam {
    pub name: String,
    pub data_type: DataType,
}

#[derive(Debug, Clone)]
pub struct MirBlock {
    pub id: usize,
    pub label: String,
    pub insts: Vec<MirInst>,
    pub terminator: MirTerminator,
}

#[derive(Clone, Debug)]
pub enum MirValue {
    Const(MirConst),
    Temp(usize),
    Param(String),
    Global(String),
    /// Reference to the implicit environment pointer of the current mire
    /// function. Used by closure bodies to load captured values.
    EnvPtr,
    /// Reference to a mire function together with the value that provides its
    /// environment pointer. For top-level functions and non-capturing closures
    /// this is `Const(None)` (i.e. `ptr null`). For capturing closures it is a
    /// temp holding the allocated environment struct.
    FunctionRef {
        name: String,
        env: Box<MirValue>,
    },
}

#[derive(Clone, Debug)]
pub enum MirConst {
    Int(i64),
    Float(f64),
    Bool(bool),
    Char(char),
    Str(String),
    None,
    Struct { ty: MirType, fields: Vec<MirConst> },
    Zero { ty: DataType },
}

#[derive(Clone, Debug)]
pub struct MirType {
    pub data_type: DataType,
}

#[derive(Debug, Clone)]
pub struct MirInst {
    pub result: Option<usize>,
    pub op: MirOp,
    pub loc: (usize, usize),
}

#[derive(Debug, Clone)]
pub enum MirOp {
    Alloca(MirType),
    Load(MirValue, MirType),
    Store(MirValue, MirValue),
    Add(MirValue, MirValue),
    Sub(MirValue, MirValue),
    Mul(MirValue, MirValue),
    SDiv(MirValue, MirValue),
    SRem(MirValue, MirValue),
    Shl(MirValue, MirValue),
    Shr(MirValue, MirValue),
    And(MirValue, MirValue),
    Or(MirValue, MirValue),
    Xor(MirValue, MirValue),
    BitAnd(MirValue, MirValue),
    BitOr(MirValue, MirValue),
    ICmp(MirCmp, MirValue, MirValue),
    FCmp(MirCmp, MirValue, MirValue),
    Call(MirValue, Vec<MirValue>, MirType),
    Gep(MirValue, Vec<MirValue>, String),
    PtrToInt(MirValue, MirType),
    IntToPtr(MirValue, MirType),
    BitCast(MirValue, MirType),
    ZExt(MirValue, MirType),
    SExt(MirValue, MirType),
    Trunc(MirValue, MirType),
    Sitofp(MirValue, MirType),
    Fptosi(MirValue, MirType),
    Fptrunc(MirValue, MirType),
    Fpext(MirValue, MirType),
    Phi(Vec<(MirValue, usize)>, MirType),
    Select(MirValue, MirValue, MirValue),
    Copy(MirValue),
    ExtractValue(MirValue, MirValue, Vec<usize>),
    InsertValue(MirValue, MirValue, Vec<usize>),
    Drop(MirValue, Ownership),
    Concat(Vec<MirValue>),
    /// Register the scope's owned values with the runtime.
    ///
    /// The registration is what an unwinding panic releases: the scope says
    /// what it owns when it opens, and the runtime gives it back when the
    /// scope closes. A build that aborts on a panic emits none of these.
    UnwindPush { scope: usize },
    /// Give the scope's values back to the runtime.
    UnwindPop,
    /// Give back the values of the scopes that are still open.
    ///
    /// A `return` leaves every open scope at once, so it hands back all of
    /// them in one go.
    UnwindPopAll { count: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ownership {
    ManagedString,
    List,
    /// A vector whose elements are strings.
    ///
    /// The vector owns the strings it holds — `vec::push::str` copies the
    /// string into the vector — so its release gives the strings back before
    /// it gives back its own block. A list of integers and a list of strings
    /// have the same shape, so the destructor is told which one it is.
    VectorOfStrings,
    Dict,
    Box,
    /// An atomic cell. The cell holds a lock and a payload, and the runtime
    /// releases both when the cell goes away.
    Atomic,
    Borrowed,
    None,
}

/// Classify ownership while the semantic type is still known.
///
/// The backend must not infer ownership from LLVM's undifferentiated `ptr`
/// type: a string, a vector, a map and a box are all pointers, and they are
/// released in four different ways.
///
/// INVARIANT: `Ownership` (the destructor) is a SUBSET of `is_owned_ptr_type`
/// (the property). Today the delta is exactly `{Slice, Set, Box, Result}`:
/// these are treated as owned and retained on alias, but have no destructor
/// here yet. When one gets a heap representation, add an `Ownership` variant
/// BEFORE wiring its free; never merge these functions.
pub fn ownership_of(ty: &DataType) -> Ownership {
    match ty {
        DataType::Str => Ownership::ManagedString,
        DataType::Vector { element_type, .. } => match element_type.as_ref() {
            // A vector of strings owns the strings it holds, so its release
            // walks them before it gives back the block of the vector.
            DataType::Str => Ownership::VectorOfStrings,
            _ => Ownership::List,
        },
        DataType::List => Ownership::List,
        DataType::Map { .. } | DataType::Dict => Ownership::Dict,
        DataType::Box { .. } => Ownership::Box,
        DataType::Atomic { .. } => Ownership::Atomic,
        DataType::Ref { inner } | DataType::RefMut { inner } => match inner.as_ref() {
            DataType::Str => Ownership::ManagedString,
            _ => Ownership::Borrowed,
        },
        _ => Ownership::None,
    }
}

/// True for a value that has exactly one owner.
///
/// A string and an atomic cell count their holders, so two bindings may hold
/// the same one and the last holder to let go is the one that frees it. A
/// vector, a map and a box do not: the storage belongs to whoever holds the
/// pointer, and handing it over is a move.
///
/// The borrow checker and the lowering have to agree on this. The checker
/// reports the move, and the lowering makes it real: the owner that lets go
/// of the value does not release it, and the new owner does.
pub fn has_single_owner(ty: &DataType) -> bool {
    matches!(
        ownership_of(ty),
        Ownership::List | Ownership::VectorOfStrings | Ownership::Dict | Ownership::Box
    )
}

#[derive(Debug, Clone)]
pub enum MirCmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl MirCmp {
    fn discriminant(&self) -> u8 {
        match self {
            MirCmp::Eq => 0,
            MirCmp::Ne => 1,
            MirCmp::Lt => 2,
            MirCmp::Le => 3,
            MirCmp::Gt => 4,
            MirCmp::Ge => 5,
        }
    }
}

#[derive(Debug, Clone)]
pub enum MirTerminator {
    Br(usize),
    BrCond(MirValue, usize, usize),
    Ret(Option<MirValue>),
    Unreachable,
}

impl MirProgram {
    pub fn new(functions: Vec<MirFunction>, entry_point: Option<String>) -> Self {
        Self {
            functions,
            entry_point,
            extern_functions: Vec::new(),
            extern_libs: Vec::new(),
            struct_types: HashMap::new(),
            globals: HashMap::new(),
            c_trampolines: Vec::new(),
        }
    }
}

impl MirFunction {
    pub fn new(name: String, params: Vec<MirParam>, ret_type: DataType) -> Self {
        Self {
            name,
            params,
            ret_type,
            blocks: Vec::new(),
            body_hash: 0,
            noinline: false,
            unwind_scopes: Vec::new(),
        }
    }

    pub fn next_temp(&self) -> usize {
        self.blocks
            .iter()
            .flat_map(|b| b.insts.iter())
            .filter_map(|inst| inst.result)
            .max()
            .map(|m| m + 1)
            .unwrap_or(0)
    }

    pub fn compute_hash(&self) -> u64 {
        let mut buf = Vec::new();
        buf.extend_from_slice(self.name.as_bytes());
        for param in &self.params {
            buf.extend_from_slice(param.name.as_bytes());
            hash_data_type(&param.data_type, &mut buf);
        }
        hash_data_type(&self.ret_type, &mut buf);
        for block in &self.blocks {
            buf.extend_from_slice(block.label.as_bytes());
            buf.extend_from_slice(&block.id.to_le_bytes());
            for inst in &block.insts {
                buf.push(inst.result.unwrap_or(255) as u8);
                hash_op(&inst.op, &mut buf);
            }
            match &block.terminator {
                MirTerminator::Br(t) => {
                    buf.extend_from_slice(&(*t as u64).to_le_bytes());
                    buf.push(0);
                }
                MirTerminator::BrCond(v, t, f) => {
                    hash_value(v, &mut buf);
                    buf.extend_from_slice(&(*t as u64).to_le_bytes());
                    buf.extend_from_slice(&(*f as u64).to_le_bytes());
                    buf.push(1);
                }
                MirTerminator::Ret(Some(v)) => {
                    buf.push(2);
                    hash_value(v, &mut buf);
                }
                MirTerminator::Ret(None) => buf.push(3),
                MirTerminator::Unreachable => buf.push(4),
            }
        }
        fnv_hash(&buf)
    }

    pub fn push_block(&mut self, label: String) -> usize {
        let id = self.blocks.len();
        self.blocks.push(MirBlock {
            id,
            label,
            insts: Vec::new(),
            terminator: MirTerminator::Unreachable,
        });
        id
    }
}

impl MirBlock {
    pub fn push(&mut self, result: Option<usize>, op: MirOp, loc: (usize, usize)) {
        self.insts.push(MirInst { result, op, loc });
    }
}

impl MirValue {
    pub fn temp(id: usize) -> Self {
        MirValue::Temp(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::ast::DataType;

    fn vector_of(element: DataType) -> DataType {
        DataType::Vector {
            element_type: Box::new(element),
            dynamic: false,
        }
    }

    #[test]
    fn a_vector_of_strings_is_released_as_a_vector_of_strings() {
        // The vector owns the strings it holds, so its release walks them
        // before it gives back the block of the vector. A vector released as
        // a plain list gave the block back and kept the strings: every string
        // a vector held stayed in the arena until the program ended.
        assert_eq!(
            ownership_of(&vector_of(DataType::Str)),
            Ownership::VectorOfStrings
        );
    }

    #[test]
    fn a_vector_of_anything_else_is_released_as_a_plain_vector() {
        // The elements of a vector of numbers are not owned values, so the
        // release of the vector is the release of its block.
        assert_eq!(ownership_of(&vector_of(DataType::I64)), Ownership::List);
        assert_eq!(ownership_of(&vector_of(DataType::Unknown)), Ownership::List);
        assert_eq!(ownership_of(&DataType::List), Ownership::List);
    }

    #[test]
    fn a_vector_of_strings_has_one_owner() {
        // The ownership of the vector does not change with the ownership of
        // its elements: a vector is handed over, not shared.
        assert!(has_single_owner(&vector_of(DataType::Str)));
        assert!(has_single_owner(&vector_of(DataType::I64)));
        assert!(!has_single_owner(&DataType::Str));
    }
}
