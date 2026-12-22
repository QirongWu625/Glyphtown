//! Mersenne Twister with the seeding of Python's `random`, so that window patterns and gardens keep their look.
pub struct Rng {
    s: [u32; 624],
    at: usize,
}

impl Rng {
    pub fn new(seed: i64) -> Self {
        let seed = seed.unsigned_abs();
        let key = [seed as u32, (seed >> 32) as u32];
        let key = &key[..if key[1] == 0 { 1 } else { 2 }];
        let mut s = [0u32; 624];
        s[0] = 19650218;
        for i in 1..624 {
            s[i] = 1812433253u32.wrapping_mul(s[i - 1] ^ (s[i - 1] >> 30)).wrapping_add(i as u32);
        }
        let mix = |s: &[u32; 624], i: usize, k: u32| s[i] ^ (s[i - 1] ^ (s[i - 1] >> 30)).wrapping_mul(k);
        let (mut i, mut j) = (1, 0);
        for step in 0..624 + 623 {
            if step < 624 {
                s[i] = mix(&s, i, 1664525).wrapping_add(key[j]).wrapping_add(j as u32);
                j = (j + 1) % key.len();
            } else {
                s[i] = mix(&s, i, 1566083941).wrapping_sub(i as u32);
            }
            i += 1;
            if i == 624 {
                s[0] = s[623];
                i = 1;
            }
        }
        s[0] = 0x8000_0000;
        Rng { s, at: 624 }
    }

    fn next(&mut self) -> u32 {
        if self.at == 624 {
            for k in 0..624 {
                let y = (self.s[k] & 0x8000_0000) | (self.s[(k + 1) % 624] & 0x7fff_ffff);
                self.s[k] = self.s[(k + 397) % 624] ^ (y >> 1) ^ if y & 1 == 1 { 0x9908_b0df } else { 0 };
            }
            self.at = 0;
        }
        let mut y = self.s[self.at];
        self.at += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }

    /// Uniform in 0..1.
    pub fn random(&mut self) -> f64 {
        let (a, b) = (self.next() >> 5, self.next() >> 6);
        (a as f64 * 67108864.0 + b as f64) / 9007199254740992.0
    }

    pub fn uniform(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.random()
    }
}

#[test]
fn matches_python() {
    let mut r = Rng::new(0);
    assert_eq!([r.random(), r.random()], [0.8444218515250481, 0.7579544029403025]);
    assert_eq!(Rng::new(-42).random(), 0.6394267984578837);
}
