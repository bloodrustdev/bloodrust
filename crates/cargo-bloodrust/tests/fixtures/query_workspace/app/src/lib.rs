pub struct Alpha {
    pub v: u32,
}

impl Alpha {
    pub fn bump(&mut self) {
        self.v += 1;
    }
}

pub fn use_alpha() {
    let mut a = Alpha { v: 0 };
    a.bump();
}

unsafe fn bare_unsafe() {}