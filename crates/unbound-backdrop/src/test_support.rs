use crate::rgba_image::RgbaImage;

pub const CANONICAL_SIZE: (u32, u32) = (1920, 1080);

pub const VERTICAL_PERIOD: u32 = 360;

const BLOBS: [(f64, f64, f64, [f64; 3]); 7] = [
    (320.0, 110.0, 105.0, [0.42, 0.12, 0.04]),
    (1060.0, 250.0, 78.0, [0.06, 0.28, 0.52]),
    (820.0, 60.0, 125.0, [0.10, 0.46, 0.16]),
    (1580.0, 190.0, 58.0, [0.48, 0.38, 0.06]),
    (170.0, 290.0, 67.0, [0.34, 0.12, 0.46]),
    (640.0, 200.0, 34.0, [0.30, 0.20, 0.10]),
    (1300.0, 320.0, 26.0, [0.10, 0.24, 0.30]),
];

pub fn synthetic_picture() -> RgbaImage {
    let (width, height) = CANONICAL_SIZE;
    RgbaImage::from_fn(width, height, |x, y| pattern(f64::from(x), f64::from(y)))
}

pub fn wallpaper_at(width: u32, height: u32) -> RgbaImage {
    let picture = synthetic_picture();
    if (width, height) == CANONICAL_SIZE {
        return picture;
    }
    picture.resize_triangle(width, height)
}

pub fn portrait_wallpaper(width: u32) -> RgbaImage {
    let band_height = (width * 9 / 16).max(1);
    let height = width * 21 / 16;
    let band = synthetic_picture().resize_triangle(width, band_height);
    let mut canvas = RgbaImage::new(width, height);
    for y in 0..height {
        let source_y = y % band_height;
        for x in 0..width {
            canvas.put_pixel(x, y, band.get_pixel(x, source_y));
        }
    }
    canvas
}

pub fn hard_edge_wallpaper(width: u32, height: u32) -> RgbaImage {
    let mut image = RgbaImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let level = if x < width / 2 { 20 } else { 235 };
            image.put_pixel(x, y, [level, level, level, 255]);
        }
    }
    image
}

fn pattern(x: f64, y: f64) -> [u8; 4] {
    let period = f64::from(VERTICAL_PERIOD);
    let base = 0.40
        + 0.14 * (std::f64::consts::TAU * x / f64::from(CANONICAL_SIZE.0)).cos()
        + 0.08 * (std::f64::consts::TAU * y / period).sin();
    let mut channels = [base, base * 0.94 + 0.02, base * 1.06];
    for (center_x, center_y, radius, tint) in BLOBS {
        let delta_x = x - center_x;
        let delta_y = wrap(y - center_y, period);
        let distance = (delta_x * delta_x + delta_y * delta_y).sqrt() / radius;
        let weight = (-distance * distance).exp();
        for (channel, offset) in channels.iter_mut().zip(tint) {
            *channel += offset * weight;
        }
    }
    [
        to_u8(channels[0]),
        to_u8(channels[1]),
        to_u8(channels[2]),
        255,
    ]
}

fn wrap(value: f64, period: f64) -> f64 {
    let wrapped = value.rem_euclid(period);
    if wrapped > period / 2.0 {
        wrapped - period
    } else {
        wrapped
    }
}

fn to_u8(value: f64) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}
