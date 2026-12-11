//! Errors: syntax errors found when a script is read, and run-time errors
//! with LotusScript's own numbers and messages.

use std::fmt;

pub const E_RETURN_WITHOUT_GOSUB: i32 = 3;
pub const E_ILLEGAL_CALL: i32 = 5;
pub const E_OVERFLOW: i32 = 6;
pub const E_SUBSCRIPT: i32 = 9;
pub const E_DIV_ZERO: i32 = 11;
pub const E_TYPE_MISMATCH: i32 = 13;
pub const E_RESUME_WITHOUT_ERROR: i32 = 20;
pub const E_NOT_DEFINED: i32 = 35;
pub const E_BAD_FILE: i32 = 52;
pub const E_FILE_NOT_FOUND: i32 = 53;
pub const E_BAD_FILE_MODE: i32 = 54;
pub const E_FILE_OPEN: i32 = 55;
pub const E_PAST_END: i32 = 62;
pub const E_PATH_ACCESS: i32 = 75;
pub const E_OBJECT_NOT_SET: i32 = 91;
pub const E_INVALID_NULL: i32 = 94;
pub const E_LIST_ITEM: i32 = 120;
pub const E_ARG_RANGE: i32 = 173;
pub const E_INVALID_POWER: i32 = 177;
pub const E_NO_MEMBER: i32 = 182;
pub const E_NOT_OBJECT: i32 = 183;
pub const E_ARG_COUNT: i32 = 185;
pub const E_MISSING_ARG: i32 = 199;
pub const E_UNINIT_ARRAY: i32 = 200;

/// LotusScript's message for an error number, as `Error$(n)` gives it in
/// 1-2-3 9.8 (tests/data/probes.txt), placeholders (`%s`) included.
/// Numbers it has no message for are "User-defined error".
pub fn message(code: i32) -> &'static str {
    match code {
        3 => "RETURN without GOSUB",
        5 => "Illegal function call",
        6 => "Overflow",
        7 => "Out of memory",
        9 => "Subscript out of range",
        11 => "Division by zero",
        13 => "Type mismatch",
        14 => "Out of string space",
        19 => "No RESUME",
        20 => "RESUME without error",
        28 => "Out of stack space",
        35 => "Sub, function or property not defined",
        48 => "Error in loading DLL",
        49 => "Bad DLL calling convention",
        51 => "Internal error[%ld-%ld]",
        52 => "Bad file name or number",
        53 => "File not found",
        54 => "Bad file mode",
        55 => "File already open",
        57 => "Device I/O error",
        58 => "File already exists",
        59 => "Bad record length",
        61 => "Disk full",
        62 => "Input past end of file",
        63 => "Bad record number",
        64 => "Bad file name",
        67 => "Too many files",
        68 => "Device unavailable",
        70 => "Permission denied",
        71 => "Disk not ready",
        74 => "Cannot rename with different drive",
        75 => "Path/file access error",
        76 => "Path not found",
        91 => "Object variable not set",
        92 => "FOR loop not initialized",
        93 => "Invalid pattern string",
        94 => "Invalid use of null",
        95 => "Cannot destroy active instance",
        96 => "File not writable",
        97 => "File not readable",
        98 => "Illegal file number",
        99 => "File not open",
        100 => "Conflicting modes supplied",
        101 => "Unable to open file",
        102 => "Illegal operation for file mode",
        103 => "Data too big for record",
        104 => "Bad attribute",
        105 => "Cannot set attribute for file",
        120 => "List item does not exist",
        150 => "Cannot find module: %s",
        151 => "Cannot find external name: %s",
        152 => "Type mismatch on external name: %s",
        153 => "Module already loaded",
        154 => "Module not found",
        155 => "Invalid module file",
        156 => "Compiler error",
        158 => "ADT error: Control procedure missing",
        159 => "Named product object does not exist",
        160 => "Unknown class of product object returned",
        161 => "ADT error: Object handle changed",
        162 => "Bad argument to external function",
        163 => "Unsupported argument type to external function",
        164 => "Unsupported return type for external function",
        165 => "External function not found",
        166 => "Event handler not attached",
        167 => "Module in use",
        168 => "Too many calls into module",
        169 => "LISTTAG argument not a list element",
        170 => "Illegal REDIM of fixed array",
        171 => "Array size exceeds maximum limit",
        172 => "Illegal LIKE pattern",
        173 => "Argument out of range",
        174 => "Illegal circular USE: %s",
        175 => "Duplicate PUBLIC name %s in USE module %s",
        176 => "Expression out of range",
        177 => "Invalid ^ operator operands",
        178 => "Error loading USE or USELSX module: %s",
        179 => "Underflow",
        180 => "Operation not supported on this platform",
        181 => "Type suffix does not match actual data type",
        182 => "Instance member %s does not exist",
        183 => "Variant does not contain an object",
        184 => "Variant does not contain a container",
        185 => "Wrong number of arguments for method",
        186 => "Name used as a method is not a method",
        187 => "Illegal use of SUB",
        188 => "Illegal use of FUNCTION",
        189 => "Illegal use of PROPERTY",
        190 => "Illegal use of read-only PROPERTY",
        191 => "List reference must contain exactly one subscript",
        192 => "ISELEMENT argument is not a list",
        193 => "Illegal DELETE",
        194 => "Not a product object",
        195 => "Event does not exist",
        196 => "Event handler argument type mismatch",
        197 => "Event handler argument count mismatch",
        198 => "Not a PUBLIC Member",
        199 => "Missing argument",
        200 => "Attempt to access uninitialized dynamic array",
        201 => "Operation is disallowed in this session",
        202 => "SET required on class instance assignment",
        203 => "Invalid collection item",
        204 => "Wrong number of collection indices",
        205 => "Not a collection object",
        _ => "User-defined error",
    }
}

/// An error while a script runs: its number, message and line.
#[derive(Debug, Clone, PartialEq)]
pub struct RunError {
    pub code: i32,
    pub message: String,
    /// The line of the statement that failed (0 until known).
    pub line: u32,
}

impl RunError {
    pub fn new(code: i32, message: impl Into<String>) -> RunError {
        RunError {
            code,
            message: message.into(),
            line: 0,
        }
    }
    pub fn code(code: i32) -> RunError {
        RunError::new(code, message(code))
    }
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {} ({})", self.line, self.message, self.code)
    }
}

/// An error reading or running a script.
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptError {
    Syntax { line: u32, message: String },
    Run(RunError),
}

impl ScriptError {
    pub fn syntax(line: u32, message: impl Into<String>) -> ScriptError {
        ScriptError::Syntax {
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScriptError::Syntax { line, message } => write!(f, "line {line}: {message}"),
            ScriptError::Run(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ScriptError {}

impl From<RunError> for ScriptError {
    fn from(e: RunError) -> Self {
        ScriptError::Run(e)
    }
}
