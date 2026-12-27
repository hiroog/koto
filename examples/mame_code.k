// The code for the machine of mame_vm.k (mame, the script language of mame.k), which mame_compile.k makes.
use "mame_value.k";

// What the machine can do. It has a stack: operators take their values from the top of it, and put the result there.
enum Op {
    Const,                      // n: which one
    Nil, True, False,
    Pop,                        // n: so many
    GetGlobal, SetGlobal,       // n: which one; setting takes the value
    LetGlobal,                  // the same, for one that may have no value yet
    GetLocal, SetLocal,         // n: its place, from the first argument on
    NewCell, GetCell, SetCell,  // the same for a variable that lies in a cell; NewCell puts what is there into a new one
    GetUp, SetUp,               // n: which one of the `ups` of this function
    Add, Sub, Mul, Div, Rem,
    Eq, Ne, Lt, Le, Gt, Ge,
    Neg, Not,
    AndJump, OrJump,            // if the top decides the result, go n further and leave it there; or else take it
    Jump, JumpIfNot,            // go n further; JumpIfNot takes a value
    Again,                      // go back (n is negative), for the next round of a loop
    RangeStart,                 // are these two numbers?
    RangeNext,                  // the next number and the end are on the stack: puts the number there, or goes n further
    EachNext,                   // The same for a list, a string or a dict (its keys), and the place in it.
    PairNext,                   // The same with two values: first the place in the list, or the key, and then what is there.
    List, Dict,                 // n: so many values are taken for it
    Index, SetIndex,            // a[i]; SetIndex takes a, i and the value
    Slice,                      // a[i..k]
    Copy2,                      // the two on the top once more
    Closure,                    // n: which of the `inner`
    Call,                       // n: so many arguments, which lie above the function
    Return,
}
struct Code { op: Op, n: i32 }

// where a new function finds a variable: in a cell on the stack, or in the `ups` of the function that makes it
struct Taken { local: bool, n: i32 }

// The code of a function, or of a whole program (`file` says where that comes from)
struct Proto {
    name: [u8],
    file: [u8],
    params: i32,
    ups: [Taken],
    inner: [*Proto],
    code: [Code],
    lines: [i32],               // where each of them comes from
    consts: [Value],
    room: i32,                  // so many places on the stack
}
