//! Turning a video's YUV into RGB. SPEC section 5: "Respect the colour
//! matrix and range."
//!
//! Pure maths, no FFmpeg: `video.rs` maps FFmpeg's names onto these types.
//! The shader gets three rows, so that `rgb = row · (y, u, v) + bias`.

/// Which standard the video's colours were made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Matrix {
    /// Standard definition (DVDs, old videos).
    Bt601,
    /// HD.
    Bt709,
    /// UHD.
    Bt2020,
}

/// Whether black and white sit at 16 and 235 ("limited", nearly every video)
/// or at 0 and 255 ("full", for example from some phones and screen recorders).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Range {
    Limited,
    Full,
}

impl Matrix {
    /// Videos often don't say. Then FFmpeg's own players guess by size:
    /// HD and larger is BT.709, anything smaller BT.601.
    pub fn guess_from_height(height: u32) -> Matrix {
        if height >= 720 {
            Matrix::Bt709
        } else {
            Matrix::Bt601
        }
    }

    /// The red and blue weights that define the standard.
    fn weights(self) -> (f32, f32) {
        match self {
            Matrix::Bt601 => (0.299, 0.114),
            Matrix::Bt709 => (0.2126, 0.0722),
            Matrix::Bt2020 => (0.2627, 0.0593),
        }
    }
}

/// Three rows for the shader: `[y, u, v, bias]` each, for red, green and
/// blue. Inputs are the texture values 0 to 1.
pub fn yuv_to_rgb_rows(matrix: Matrix, range: Range) -> [[f32; 4]; 3] {
    let (kr, kb) = matrix.weights();
    let kg = 1.0 - kr - kb;
    // From Y in 0..1 and U, V in -0.5..0.5 to RGB.
    let m = [
        [1.0, 0.0, 2.0 * (1.0 - kr)],
        [
            1.0,
            -2.0 * kb * (1.0 - kb) / kg,
            -2.0 * kr * (1.0 - kr) / kg,
        ],
        [1.0, 2.0 * (1.0 - kb), 0.0],
    ];
    // From texture values to Y in 0..1 and U, V in -0.5..0.5:
    // y' = scale_y * y + offset_y, and the same for u and v.
    let (scale_y, offset_y, scale_c) = match range {
        Range::Limited => (255.0 / 219.0, -16.0 / 219.0, 255.0 / 224.0),
        Range::Full => (1.0, 0.0, 1.0),
    };
    let offset_c = -128.0 / 255.0 * scale_c;
    let scale = [scale_y, scale_c, scale_c];
    let offset = [offset_y, offset_c, offset_c];

    let mut rows = [[0.0; 4]; 3];
    for (row, coefficients) in rows.iter_mut().zip(m) {
        for i in 0..3 {
            row[i] = coefficients[i] * scale[i];
            row[3] += coefficients[i] * offset[i];
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert(rows: [[f32; 4]; 3], y: u8, u: u8, v: u8) -> [f32; 3] {
        let yuv = [
            f32::from(y) / 255.0,
            f32::from(u) / 255.0,
            f32::from(v) / 255.0,
        ];
        rows.map(|r| r[0] * yuv[0] + r[1] * yuv[1] + r[2] * yuv[2] + r[3])
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
    }

    #[test]
    fn limited_black_and_white() {
        for matrix in [Matrix::Bt601, Matrix::Bt709, Matrix::Bt2020] {
            let rows = yuv_to_rgb_rows(matrix, Range::Limited);
            assert!(close(convert(rows, 16, 128, 128), [0.0; 3]), "{matrix:?}");
            assert!(close(convert(rows, 235, 128, 128), [1.0; 3]), "{matrix:?}");
        }
    }

    #[test]
    fn full_black_and_white() {
        let rows = yuv_to_rgb_rows(Matrix::Bt709, Range::Full);
        assert!(close(convert(rows, 0, 128, 128), [0.0; 3]));
        assert!(close(convert(rows, 255, 128, 128), [1.0; 3]));
    }

    #[test]
    fn pure_red_in_each_standard() {
        // Limited-range red, from the standards' tables.
        let rows = yuv_to_rgb_rows(Matrix::Bt601, Range::Limited);
        assert!(close(convert(rows, 81, 90, 240), [1.0, 0.0, 0.0]));
        let rows = yuv_to_rgb_rows(Matrix::Bt709, Range::Limited);
        assert!(close(convert(rows, 63, 102, 240), [1.0, 0.0, 0.0]));
    }

    #[test]
    fn the_matrix_matters() {
        // The same pixel looks different under BT.601 and BT.709: getting
        // this wrong makes skin tones too green or too red.
        let a = convert(yuv_to_rgb_rows(Matrix::Bt601, Range::Limited), 81, 90, 240);
        let b = convert(yuv_to_rgb_rows(Matrix::Bt709, Range::Limited), 81, 90, 240);
        assert!((a[1] - b[1]).abs() > 0.05);
    }

    #[test]
    fn guesses_by_size() {
        assert_eq!(Matrix::guess_from_height(480), Matrix::Bt601);
        assert_eq!(Matrix::guess_from_height(576), Matrix::Bt601);
        assert_eq!(Matrix::guess_from_height(720), Matrix::Bt709);
        assert_eq!(Matrix::guess_from_height(1080), Matrix::Bt709);
    }
}
