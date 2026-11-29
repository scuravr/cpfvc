//! 固定長の遅延線。処理をオフにしたときも全体の遅延が変わらないようにするために使う。

pub struct Delay {
    buf: Vec<f32>,
    pos: usize,
}

impl Delay {
    pub fn new(samples: usize) -> Self {
        Self {
            buf: vec![0.0; samples],
            pos: 0,
        }
    }

    pub fn reset(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }

    /// 入力を遅延させて出力に書く。メモリを確保しない。
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        assert_eq!(input.len(), output.len());
        if self.buf.is_empty() {
            output.copy_from_slice(input);
            return;
        }
        for (o, &i) in output.iter_mut().zip(input) {
            *o = self.buf[self.pos];
            self.buf[self.pos] = i;
            self.pos += 1;
            if self.pos == self.buf.len() {
                self.pos = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_by_n() {
        let mut d = Delay::new(3);
        let mut out = [0.0; 6];
        d.process(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &mut out);
        assert_eq!(out, [0.0, 0.0, 0.0, 1.0, 2.0, 3.0]);
    }

    #[test]
    fn zero_delay_passes_through() {
        let mut d = Delay::new(0);
        let mut out = [0.0; 2];
        d.process(&[1.0, 2.0], &mut out);
        assert_eq!(out, [1.0, 2.0]);
    }
}
