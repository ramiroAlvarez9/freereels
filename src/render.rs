//! Matemática del encuadre vertical 9:16.
//!
//! Todo acá es **puro**: entra geometría, sale geometría. Sin ffmpeg, sin IO.
//! Eso permite testear los casos que rompen de verdad (fuente más angosta que
//! 9:16, offsets impares, fuente ya vertical) sin generar un solo frame.

/// Ancho/alto objetivo: 9:16 = 0.5625.
pub const TARGET_RATIO: f64 = 9.0 / 16.0;

/// Resolución de entrega.
pub const OUT_W: u32 = 1080;
pub const OUT_H: u32 = 1920;

/// Un rectángulo de recorte en píxeles de la fuente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CropRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl CropRect {
    /// Fragmento del filtro `crop` de ffmpeg: `crop=w:h:x:y`.
    pub fn filter(&self) -> String {
        format!("crop={}:{}:{}:{}", self.w, self.h, self.x, self.y)
    }

    /// Centro horizontal de la caja (para reutilizarla al seguir una cara).
    pub fn center_x(&self) -> f64 {
        self.x as f64 + self.w as f64 / 2.0
    }

    /// Clampa un rectángulo a los límites de la fuente, manteniendo el tamaño.
    pub fn clamped(self, src_w: u32, src_h: u32) -> Self {
        let max_x = src_w.saturating_sub(self.w);
        let max_y = src_h.saturating_sub(self.h);
        Self {
            x: self.x.min(max_x),
            y: self.y.min(max_y),
            ..self
        }
    }
}

/// Redondea hacia abajo al par más cercano, **sin piso**. Para offsets: un
/// offset de 1 debe quedar en 0, no en 2.
///
/// H.264 con chroma 4:2:0 requiere ancho y alto pares, y offsets pares: un
/// crop impar se ve como desplazamiento de color. No es opcional.
pub fn even_floor(value: u32) -> u32 {
    value & !1
}

/// Como `even_floor`, pero con piso en 2 para **tamaños** de crop: un tamaño
/// cero en el filtro `crop` de ffmpeg es inválido.
pub fn even_size(value: u32) -> u32 {
    even_floor(value).max(2)
}

/// Calcula el recorte 9:16 **centrado** para una fuente de `src_w` x `src_h`.
///
/// - Fuente más ancha que 9:16 (horizontal, 16:9) → recorta a lo ancho.
/// - Fuente más angosta que 9:16 (cuadrada, vertical) → recorta a lo alto.
///
/// La caja resultante siempre queda **dentro** de la fuente; lo que sobre lo
/// cubre el `scale` del paso siguiente hasta 1080x1920.
pub fn centered_crop(src_w: u32, src_h: u32) -> CropRect {
    let src_w = even_size(src_w);
    let src_h = even_size(src_h);

    // Ancho que ocuparía el 9:16 completo a partir del alto.
    let full_w = (src_h as f64 * TARGET_RATIO).floor() as u32;
    if full_w <= src_w {
        let w = even_size(full_w);
        CropRect {
            x: even_floor(src_w.saturating_sub(w) / 2),
            y: 0,
            w,
            h: src_h,
        }
    } else {
        // La fuente es más angosta que 9:16: recortamos alto al 9:16 del ancho.
        let full_h = (src_w as f64 / TARGET_RATIO).floor() as u32;
        let h = even_size(full_h).min(src_h);
        CropRect {
            x: 0,
            y: even_floor(src_h.saturating_sub(h) / 2),
            w: src_w,
            h,
        }
    }
}

/// Recorte 9:16 centrado **en una coordenada X** dada (el centro de una cara).
/// Clampea para que nunca se salga de la fuente.
pub fn crop_around_x(src_w: u32, src_h: u32, center_x: f64) -> CropRect {
    let base = centered_crop(src_w, src_h);
    let desired = center_x - base.w as f64 / 2.0;
    let max_x = src_w.saturating_sub(base.w);
    let x = desired.round().clamp(0.0, max_x as f64) as u32;
    CropRect {
        x: even_floor(x),
        ..base
    }
}

/// Lienzo `scale` + `crop` equivalente al filtro encadenado final
/// (`scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920`).
///
/// Existe para testear la equivalencia en vez de confiar en el orden de filtros.
///
/// El escaneo previo encontró un borde real: con `scale=1.7822` el alto escalado
/// es `1924.8 → 1924`, y un `y` calculado como `(1924-1920)/2 = 2` **más** el
/// clamping a par podía dar `4`, dejando un pixel sin cubrir. Por eso los
/// offsets se alinean hacia abajo y se clampean contra el lienzo escalado.
pub fn scale_then_crop(src: CropRect) -> (f64, CropRect) {
    let scale = (OUT_W as f64 / src.w as f64).max(OUT_H as f64 / src.h as f64);
    let scaled_w = (src.w as f64 * scale).floor().max(OUT_W as f64) as u32;
    let scaled_h = (src.h as f64 * scale).floor().max(OUT_H as f64) as u32;

    let max_x = scaled_w - OUT_W;
    let max_y = scaled_h - OUT_H;
    let x = even_floor(((scaled_w - OUT_W) / 2).min(max_x));
    let y = even_floor(((scaled_h - OUT_H) / 2).min(max_y));
    (
        scale,
        CropRect {
            x,
            y,
            w: OUT_W,
            h: OUT_H,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landscape_1080p_crops_to_narrow_center() {
        // 1920x1080 → 1080 * 9/16 = 607.5, que se redondea a par hacia abajo: 606.
        let c = centered_crop(1920, 1080);
        assert_eq!(c.h, 1080);
        assert_eq!(c.w, 606);
        // (1920 - 606) / 2 = 657, alineado a par hacia abajo: 656.
        assert_eq!(c.x, 656);
        assert_eq!(c.y, 0);
        assert!(c.x.is_multiple_of(2) && c.w.is_multiple_of(2));
        // Lo que importa: el recorte queda centrado (±1 px es imperceptible).
        assert!((c.center_x() - 960.0).abs() <= 1.0);
    }

    #[test]
    fn four_by_three_source_is_handled() {
        // 640x480 → más ancha que 0.5625 pero menos que 16:9.
        let c = centered_crop(640, 480);
        assert_eq!(c.h, 480);
        assert_eq!(c.w, 270); // 480 * 0.5625 = 270
        assert_eq!(c.x, 184); // (640 - 270) / 2 = 185 → par hacia abajo
        assert!(c.w.is_multiple_of(2));
        assert!((c.center_x() - 320.0).abs() <= 1.0);
    }

    #[test]
    fn already_vertical_source_needs_no_width_crop() {
        // 1080x1920 ya es 9:16 exacto.
        let c = centered_crop(1080, 1920);
        assert_eq!(
            c,
            CropRect {
                x: 0,
                y: 0,
                w: 1080,
                h: 1920
            }
        );
    }

    #[test]
    fn square_source_crops_width_to_nine_sixteen() {
        // 1080x1080: en vez de recortar alto (lo que agrandaría y perdería
        // encuadre), recortamos ancho hasta el 9:16 del alto: 606x1080.
        let c = centered_crop(1080, 1080);
        assert_eq!(
            c,
            CropRect {
                x: 236,
                y: 0,
                w: 606,
                h: 1080
            }
        );
        let (scale, out) = scale_then_crop(c);
        // Para 606x1080 domina el factor del **ancho** (1.7822 > 1.7778): el
        // alto queda en 1924.75 y el clamp a par desperdicia los 4.75 px.
        assert!((scale - OUT_W as f64 / 606.0).abs() < 1e-9, "{scale}");
        assert!(scale * 1080.0 >= OUT_H as f64);
        assert_eq!((out.w, out.h), (OUT_W, OUT_H));
    }

    #[test]
    fn very_tall_source_crops_inside_the_height() {
        // 500x2000: en vez de recortar ancho (el 9:16 del alto no entra en
        // 500), recortamos alto a 888 y centramos verticalmente.
        let c = centered_crop(500, 2000);
        assert_eq!(
            c,
            CropRect {
                x: 0,
                y: 556,
                w: 500,
                h: 888
            }
        );
        let (_, out) = scale_then_crop(c);
        assert_eq!((out.w, out.h), (OUT_W, OUT_H));
    }

    #[test]
    fn never_returns_zero_sized_crop() {
        let c = centered_crop(1, 1);
        assert!(c.w >= 2 && c.h >= 2, "{c:?}");
        let c = centered_crop(0, 0);
        assert!(c.w >= 2 && c.h >= 2, "{c:?}");
    }

    #[test]
    fn all_dims_and_offsets_are_even() {
        for (w, h) in [
            (1920, 1080),
            (1280, 720),
            (3840, 2160),
            (640, 480),
            (1080, 1080),
            (1000, 1000),
            (1918, 1079),
        ] {
            let c = centered_crop(w, h);
            assert_eq!(c.w % 2, 0, "{w}x{h} → {c:?}");
            assert_eq!(c.h % 2, 0, "{w}x{h} → {c:?}");
            assert_eq!(c.x % 2, 0, "{w}x{h} → {c:?}");
            assert_eq!(c.y % 2, 0, "{w}x{h} → {c:?}");
            assert!(c.x + c.w <= w.max(2), "{w}x{h} → {c:?}");
            assert!(c.y + c.h <= h.max(2), "{w}x{h} → {c:?}");
        }
    }

    #[test]
    fn crop_around_x_follows_face_and_clamps() {
        let src_w = 1920;
        let base = centered_crop(src_w, 1080);

        // Cara en el centro: igual al centrado.
        assert_eq!(crop_around_x(1920, 1080, 960.0).x, base.x);

        // Cara a la izquierda: el crop se pega al borde 0.
        assert_eq!(crop_around_x(1920, 1080, 10.0).x, 0);

        // Cara a la derecha: se pega al máximo.
        let r = crop_around_x(1920, 1080, 1910.0);
        assert_eq!(r.x, src_w - base.w);

        // Cualquier X produce un rect válido.
        for cx in 0..=1920 {
            let r = crop_around_x(1920, 1080, cx as f64);
            assert!(r.x + r.w <= 1920, "cx={cx} → {r:?}");
            assert_eq!(r.x % 2, 0);
        }
    }

    #[test]
    fn scale_then_crop_lands_exactly_on_1080x1920() {
        for (w, h) in [
            (1920, 1080),
            (1280, 720),
            (640, 480),
            (1080, 1920),
            (1080, 1080),
        ] {
            let src = centered_crop(w, h);
            let (scale, out) = scale_then_crop(src);
            assert_eq!((out.w, out.h), (OUT_W, OUT_H), "{w}x{h}");

            // El crop nunca debe salirse del lienzo escalado (borde real: el
            // alto escalado trunca y deja un pixel, ver la doc de la función).
            let scaled_w = (src.w as f64 * scale).floor() as u32;
            let scaled_h = (src.h as f64 * scale).floor() as u32;
            assert!(
                out.x + out.w <= scaled_w,
                "{w}x{h} → {out:?} sobre {scaled_w}"
            );
            assert!(
                out.y + out.h <= scaled_h,
                "{w}x{h} → {out:?} sobre {scaled_h}"
            );
        }
    }

    #[test]
    fn filter_string_is_well_formed() {
        let c = CropRect {
            x: 12,
            y: 0,
            w: 606,
            h: 1080,
        };
        assert_eq!(c.filter(), "crop=606:1080:12:0");
    }
}
