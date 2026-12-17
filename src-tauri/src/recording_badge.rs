//! 트레이 아이콘에 "녹음 중" 표시(빨간 점)를 그려 넣는다.
//!
//! 아이콘 파일을 따로 만들어 두지 않고, 원래 아이콘의 픽셀에 점을 덧그려 만든다.
//! 아이콘을 바꾸더라도 녹음 중 아이콘이 자동으로 따라온다.

/// 빨간 점의 지름이 아이콘 한 변에서 차지하는 비율.
const DOT_DIAMETER_RATIO: f32 = 0.5;
/// 점 둘레의 흰 테두리 두께가 점 반지름에서 차지하는 비율. 어두운 아이콘 위에서도 점이 보이게 한다.
const RING_RATIO: f32 = 0.22;

const RED: [u8; 4] = [235, 50, 50, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

/// RGBA 픽셀(가로 `width` × 세로 `height`)의 오른쪽 아래에 빨간 점을 그린 새 픽셀을 돌려준다.
pub fn with_recording_dot(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut pixels = rgba.to_vec();
    let radius = width.min(height) as f32 * DOT_DIAMETER_RATIO / 2.0;
    let center_x = width as f32 - radius;
    let center_y = height as f32 - radius;

    for y in 0..height {
        for x in 0..width {
            // 픽셀의 한가운데에서 점의 중심까지의 거리.
            let distance =
                ((x as f32 + 0.5 - center_x).powi(2) + (y as f32 + 0.5 - center_y).powi(2)).sqrt();
            let color = if distance <= radius * (1.0 - RING_RATIO) {
                RED
            } else if distance <= radius {
                WHITE
            } else {
                continue;
            };
            let offset = ((y * width + x) * 4) as usize;
            if let Some(pixel) = pixels.get_mut(offset..offset + 4) {
                pixel.copy_from_slice(&color);
            }
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: u32 = 32;
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    fn blue_icon() -> Vec<u8> {
        BLUE.repeat((SIZE * SIZE) as usize)
    }

    fn pixel(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
        let offset = ((y * SIZE + x) * 4) as usize;
        [
            pixels[offset],
            pixels[offset + 1],
            pixels[offset + 2],
            pixels[offset + 3],
        ]
    }

    #[test]
    fn a_red_dot_is_drawn_in_the_bottom_right_corner() {
        let badged = with_recording_dot(&blue_icon(), SIZE, SIZE);

        // 점의 지름은 16픽셀이므로 중심은 (24, 24)다.
        assert_eq!(pixel(&badged, 24, 24), RED);
    }

    #[test]
    fn the_dot_has_a_white_ring_so_it_shows_on_dark_icons() {
        let badged = with_recording_dot(&blue_icon(), SIZE, SIZE);

        // 중심에서 왼쪽으로 반지름 가까이 간 곳.
        assert_eq!(pixel(&badged, 17, 24), WHITE);
    }

    #[test]
    fn the_rest_of_the_icon_is_left_as_it_was() {
        let badged = with_recording_dot(&blue_icon(), SIZE, SIZE);

        assert_eq!(pixel(&badged, 0, 0), BLUE);
        assert_eq!(pixel(&badged, 10, 24), BLUE);
        assert_eq!(pixel(&badged, 24, 10), BLUE);
        assert_eq!(badged.len(), blue_icon().len());
    }

    #[test]
    fn pixel_data_shorter_than_the_stated_size_does_not_panic() {
        let truncated = vec![0_u8; 10];

        assert_eq!(with_recording_dot(&truncated, SIZE, SIZE).len(), 10);
    }
}
