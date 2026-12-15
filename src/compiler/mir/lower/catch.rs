// The lowering of `catch { ... }`.
//
// A catcher is a point a panic may come back to. The runtime opens it before
// the body runs, and the body runs under it: a panic in the body releases
// what the body owns and comes back to the catcher, and the answer of the
// expression is `Some(message)`; a body that finishes on its own answers
// `None`.
//
// The catcher lives in the frame of the function that holds the expression,
// so the body is lowered as a block of that function and not as a closure of
// its own. A closure would run in a frame of its own, and the panic would
// unwind through it on the way to the catcher — which is right, but the
// values the body owns would be released by the closure's own scope and the
// catcher would come back to a frame that no longer holds the body's
// bindings. The body is a block: the bindings around it are the bindings the
// body sees, and the body may assign to them.
//
// The `setjmp` that opens the catcher is *this* function's, and that is not
// a detail: a `longjmp` brings back the stack pointer and the program
// counter that the `setjmp` saved, so the frame that saved them has to
// still be standing when the jump lands. A `setjmp` inside a function of
// the runtime would save the state of that function, and that function is
// gone by the time the panic arrives. So the runtime only answers the
// buffer, and the buffer is handed to `setjmp` here, in the frame that the
// panic has to come back to.

use super::MirLower;
use crate::compiler::mir::{
    DataType, MirCmp, MirConst, MirOp, MirTerminator, MirType, MirValue,
};
use crate::parser::ast::Statement;

impl MirLower {
    /// Lower `catch { ... }` into a `maybe[str]`.
    ///
    /// The value is `None` when the body finished on its own and
    /// `Some(message)` when a panic was caught on the way.
    pub(crate) fn lower_catch_expression(
        &mut self,
        body: &[Statement],
        loc: (usize, usize),
    ) -> MirValue {
        let maybe_ty = DataType::Maybe {
            inner: Box::new(DataType::Str),
        };
        let struct_ty = MirType {
            data_type: maybe_ty.clone(),
        };

        let pre = self.current_block;

        // The catcher opens before the body runs. The runtime answers the
        // buffer the jump comes back to.
        let buffer = self.new_temp();
        self.func.blocks[pre].push(
            Some(buffer),
            MirOp::Call(
                MirValue::Global("rt_catch_begin".to_string()),
                Vec::new(),
                MirType {
                    data_type: DataType::Unknown,
                },
            ),
            loc,
        );
        // The jump comes back to this call, in this frame. The value it
        // answers is undefined after that — the jump restores the machine
        // state, and the value of the call is not part of it — so the answer
        // of the catcher is asked to the runtime below.
        self.func.blocks[pre].push(
            None,
            MirOp::Call(
                MirValue::Global("setjmp".to_string()),
                vec![MirValue::temp(buffer)],
                MirType {
                    data_type: DataType::I32,
                },
            ),
            loc,
        );
        // Whether a panic came back to the catcher. The answer lives in the
        // frame of the catcher, where the jump cannot reach it.
        let state = self.new_temp();
        self.func.blocks[pre].push(
            Some(state),
            MirOp::Call(
                MirValue::Global("rt_catch_state".to_string()),
                Vec::new(),
                MirType {
                    data_type: DataType::I64,
                },
            ),
            loc,
        );
        let is_panic = self.new_temp();
        self.func.blocks[pre].push(
            Some(is_panic),
            MirOp::ICmp(
                MirCmp::Ne,
                MirValue::temp(state),
                MirValue::Const(MirConst::Int(0)),
            ),
            loc,
        );

        let body_block = self.new_block("catch_body");
        let panic_block = self.new_block("catch_panic");
        let end_block = self.new_block("catch_end");

        self.func.blocks[pre].terminator = MirTerminator::BrCond(
            MirValue::temp(is_panic),
            panic_block,
            body_block,
        );

        // The answer lives in a slot both paths can fill. A `phi` would do the
        // same, but the slot is what the rest of the lowering already uses
        // for a value that two branches produce.
        let result_ptr = self.new_temp();
        self.func.blocks[pre].push(Some(result_ptr), MirOp::Alloca(struct_ty.clone()), loc);

        // The body runs in a scope of its own: what it owns is released when
        // it ends, and released by the unwinder when a panic travels through.
        self.current_block = body_block;
        self.begin_scope();
        let depth_before = self.catch_depth;
        self.catch_depth = depth_before + 1;
        for statement in body {
            self.lower_statement(statement);
        }
        // The body may have closed the catchers on its way out — a `return`, a
        // `break`, or a `continue` that leaves it — and the counter follows
        // what the body did. A body that finished on its own still has its
        // catcher open, and the counter goes back to what it was.
        if self.catch_depth > depth_before {
            self.catch_depth = depth_before;
        }

        // A body that ended in `return`, `break`, or `continue` already left
        // the function or the loop, and the path it took closed the catcher
        // and released what the body owns. Only a body that fell through
        // reaches the end of the block.
        let fell_through = matches!(
            self.func.blocks[self.current_block].terminator,
            MirTerminator::Unreachable
        );
        if fell_through {
            self.end_scope_and_release();
            // The body finished on its own: the catcher closes with no
            // message and the answer is the empty `maybe`.
            self.emit_catch_end(0, loc);
            let none = self.lower_maybe_none(&maybe_ty, loc);
            self.func.blocks[self.current_block].push(
                None,
                MirOp::Store(MirValue::temp(result_ptr), none),
                loc,
            );
            self.func.blocks[self.current_block].terminator = MirTerminator::Br(end_block);
        }

        // The panic came back: the catcher hands over the message of the
        // panic, and the answer carries it.
        self.current_block = panic_block;
        let message = self.new_temp();
        self.func.blocks[panic_block].push(
            Some(message),
            MirOp::Call(
                MirValue::Global("rt_catch_end".to_string()),
                vec![MirValue::Const(MirConst::Int(1))],
                MirType {
                    data_type: DataType::Unknown,
                },
            ),
            loc,
        );
        // The message of the runtime is a plain C string that lives in a
        // buffer of the runtime. The answer carries a string of the language,
        // which is a managed one: it is copied, and the copy is what the
        // program owns.
        let managed = self.new_temp();
        self.func.blocks[panic_block].push(
            Some(managed),
            MirOp::Call(
                MirValue::Global("rt_managed_from_cstr".to_string()),
                vec![MirValue::temp(message)],
                MirType {
                    data_type: DataType::Unknown,
                },
            ),
            loc,
        );
        let some = self.lower_maybe_some(MirValue::temp(managed), &maybe_ty, loc);
        self.func.blocks[panic_block].push(
            None,
            MirOp::Store(MirValue::temp(result_ptr), some),
            loc,
        );
        self.func.blocks[panic_block].terminator = MirTerminator::Br(end_block);

        self.current_block = end_block;
        let loaded = self.new_temp();
        self.func.blocks[end_block].push(
            Some(loaded),
            MirOp::Load(MirValue::temp(result_ptr), struct_ty),
            loc,
        );
        MirValue::temp(loaded)
    }

    /// Build the `Some` of a `maybe[T]`.
    ///
    /// The representation is unboxed: `{ i1 tag, T value }`, with the tag set
    /// to 1 for a `Some`.
    fn lower_maybe_some(
        &mut self,
        value: MirValue,
        maybe_ty: &DataType,
        loc: (usize, usize),
    ) -> MirValue {
        let struct_ty = MirType {
            data_type: maybe_ty.clone(),
        };
        let ptr = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(ptr),
            MirOp::Alloca(struct_ty.clone()),
            loc,
        );
        let base = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(base),
            MirOp::Load(MirValue::temp(ptr), struct_ty.clone()),
            loc,
        );
        // The tag is a one-bit field, so the constant has to be a boolean: an
        // integer constant lands an `i64` in an `i1` slot and the module does
        // not verify.
        let with_tag = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(with_tag),
            MirOp::InsertValue(
                MirValue::temp(base),
                MirValue::Const(MirConst::Bool(true)),
                vec![0],
            ),
            loc,
        );
        let with_value = self.new_temp();
        self.func.blocks[self.current_block].push(
            Some(with_value),
            MirOp::InsertValue(MirValue::temp(with_tag), value, vec![1]),
            loc,
        );
        MirValue::temp(with_value)
    }

    /// Close the catcher of the `catch` that is being lowered.
    ///
    /// The answer of the runtime is the message of the panic when there was
    /// one, and nothing when the protected code finished on its own.
    fn emit_catch_end(&mut self, caught: i64, loc: (usize, usize)) {
        let block = self.current_block;
        self.func.blocks[block].push(
            None,
            MirOp::Call(
                MirValue::Global("rt_catch_end".to_string()),
                vec![MirValue::Const(MirConst::Int(caught))],
                MirType {
                    data_type: DataType::Unknown,
                },
            ),
            loc,
        );
    }

    /// Close the catchers that are open in this function.
    ///
    /// A `return`, a `break`, or a `continue` that leaves the body of a
    /// `catch` leaves the catcher behind. The catcher points at a frame that
    /// is about to be gone, and a later panic would come back to nothing, so
    /// the catchers are closed on the way out.
    pub(crate) fn close_open_catchers(&mut self) {
        if self.catch_depth == 0 {
            return;
        }
        let count = self.catch_depth;
        self.catch_depth = 0;
        let block = self.current_block;
        for _ in 0..count {
            self.func.blocks[block].push(
                None,
                MirOp::Call(
                    MirValue::Global("rt_catch_close_top".to_string()),
                    Vec::new(),
                    MirType {
                        data_type: DataType::None,
                    },
                ),
                (0, 0),
            );
        }
    }
}
