use anyhow::{Result, ensure};
use std::ffi::{CStr, c_void};
unsafe extern "C" {
    fn script_new() -> *mut c_void;
    fn script_free(p: *mut c_void);
    fn run_chunk(p: *mut c_void, src: *const u8, len: usize, out: *mut i8, cap: usize) -> i32;
}
pub struct Script(*mut c_void);
impl Drop for Script {
    fn drop(&mut self) {
        unsafe { script_free(self.0) }
    }
}
impl Script {
    pub fn new() -> Result<Self> {
        // Own exactly one VM per measure. No C pointer escapes or crosses threads.
        let p = unsafe { script_new() };
        ensure!(!p.is_null(), "Lua allocation");
        let mut s = Self(p);
        s.run(r#"dofile,loadfile,load,collectgarbage,pcall,xpcall,print,warn,setmetatable,getmetatable=nil
 string.dump=nil
 SKIN={}
 SELF={}
 function SKIN:GetVariable(k,d) return _vars[string.lower(k)] or d end
 function SELF:GetOption(k,d) return _opts[string.lower(k)] or d end
 function SKIN:GetMeasure(k)
 local n=string.lower(k)
 return {GetValue=function() return _nums[n] or 0 end, GetStringValue=function() return _text[n] or '' end}
 end
 function SKIN:Bang(...) _cmd=_cmd..'['..table.concat({...},' ')..']' end"#)?;
        Ok(s)
    }
    pub fn run(&mut self, code: &str) -> Result<String> {
        let mut out = [0i8; 4096];
        // C writes at most cap bytes including a NUL and consumes the slice synchronously.
        unsafe {
            let status = run_chunk(
                self.0,
                code.as_ptr(),
                code.len(),
                out.as_mut_ptr(),
                out.len(),
            );
            let msg = CStr::from_ptr(out.as_ptr()).to_string_lossy().into_owned();
            ensure!(status == 0, "{msg}");
            Ok(msg)
        }
    }
}
pub fn quote(s: &str) -> String {
    format!(
        "\"{}\"",
        s.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\r', "\\r")
            .replace('\n', "\\n")
    )
}
#[test]
fn bounded() {
    let mut s = Script::new().unwrap();
    assert_eq!(s.run("return 3*4").unwrap(), "12");
    assert!(s.run("while true do end").is_err());
    assert!(s.run("return os.execute('')").is_err());
}
