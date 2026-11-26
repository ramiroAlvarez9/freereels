# FreeReels — Handoff de diseño (07)

Sistema: **Apple HIG dark-first, Ruta A «Calma tonal»** — superficies sólidas con capas tonales, un solo accent para acción/foco/selección, tipografía que hace la jerarquía y controles de 28–32 px. Sin blur, sin vibrancy, sin decoración.

---

## 1. Tokens

### Color (implementar como paleta de `iced::theme::Custom`)

| Token | Hex | Uso |
|---|---|---|
| `bg` | `#1E1E1E` | Fondo de ventana |
| `surface` | `#282828` | Fondo secundario / panel / sidebar |
| `surface-2` | `#2C2C2E` | Elevado / tarjeta / input |
| `surface-3` | `#333337` | Hover / control activo |
| `sep` | `#3A3A3C` | Separador |
| `sep-strong` | `#4B4B4E` | Borde de control |
| `fg` | `#F5F5F7` | Label primario |
| `fg-2` | `#A1A1A6` | Label secundario |
| `muted` | `#86868B` | Terciario |
| `muted-2` | `#6E6E73` | Placeholder / inactivo |
| `accent` | `#0A84FF` | Acción, foco, selección |
| `accent-hover` | `#1A8CFF` | Hover de primario |
| `accent-active` | `#0970D6` | Press de primario |
| `success` | `#30D158` | Solo «listo» |
| `warning` | `#FFD60A` | Advertencia |
| `danger` | `#FF453A` | Solo error |
| `focus-ring` | `rgba(10,132,255,.5)` | Anillo de foco (3px) |

Reglas: un solo accent; verde solo para «listo», rojo solo para error. Contraste AA sobre `#1E1E1E` (label primario ~15:1, secundario ~7:1, muted ~4.8:1).

### Tipografía

| Rol | Tamaño | Peso | Familia |
|---|---|---|---|
| Título de pantalla | 28 / 22 | 600 | Inter (mockup: SF Pro Display) |
| Lectura | 17 | 400 | Inter |
| Título de fila / valor | 15 | 500 | Inter |
| Control / metadata | 13 | 400 | Inter |
| Micro etiqueta | 11 | 600 (caps, +.08em) | Inter |
| Timecodes | 13 / 12 | 400 | JetBrains Mono (mockup: SF Mono) |

### Radio y espaciado

- Radios: 6 px (controles) · 8 px (filas, chips) · 10 px (cards, banners) · 12 px (sheet, ventana).
- Base de espaciado 8 px; filas de candidatos a 46 px de alto.

---

## 2. Inventario de componentes → widgets de iced

`Button`, `TextInput`, `Checkbox`, `Toggler`, `Slider`, `ProgressBar`, `PickList`, `Scrollable`, `Container`, `Column`, `Row`, `Space`, `Canvas` son núcleo de `iced`. Los marcados con `iced_aw` vienen de la crate `iced_aw` (community, Apache-2.0/MIT). Los marcados «custom» son composiciones con estilo propio.

| Componente | Estados | Widget iced |
|---|---|---|
| Botón primario | default/hover/pressed/disabled | `Button` + `theme::Button::Custom` (accent) |
| Botón secundario | default/hover/pressed | `Button` custom (surface-2 + borde) |
| Botón ghost | default/hover | `Button` custom (transparente, texto accent) |
| Botón peligro | default/hover/pressed | `Button` custom (danger) |
| Icon button | default/hover/focus | `Button` + icono |
| Text field | default/hover/focus/error | `TextInput` custom (dark) |
| Select / chip «Selector» | default/abierto | `iced_aw::ComboBox` o `Menu` |
| Checkbox | checked/unchecked/focus | `Checkbox` custom |
| Switch | on/off | `Toggler` custom |
| Slider | — | `Slider` |
| Progress bar | determinada/indeterminada | `ProgressBar` (indeterminada: `iced_aw::Spinner` o `Canvas`) |
| Segmented control | 2 opciones | custom: `Row` de `Button` |
| Status dot | ok/warn/err/idle | `Container` circular |
| Banner (info/err/warn) | — | custom: `Container` + `Row` + `Column` |
| Badge | ok/err/idle | `Container` + `Text` |
| Card | — | `Container` custom (o `iced_aw::Card`) |
| Fila de lista | hover/selected | custom: `Row` dentro de `Scrollable` |
| Sheet / dialog | abierto | `iced_aw::Modal` |
| Popover | abierto | `iced_aw::Menu` |
| Tooltip | hover | `iced_aw::Tooltip` |
| kbd hint | — | `Text` mono |
| Spinner | cargando | `iced_aw::Spinner` (o `Canvas` custom) |
| Sidebar (pasos) | done/active/pending | custom: `Column` + `Button` |
| Toolbar | — | `Row` + `Container` |

> **Nota sobre el chrome:** el titlebar (semáforos + título) lo dibuja el SO vía `window::Settings`. FreeReels **no** lo pinta. En el mockup aparece solo como contexto.

---

## 3. Fuentes e iconos (licencias)

### Fuentes
- **Inter** (SIL Open Font License 1.1) — reemplaza SF Pro en Windows/Linux. Embebé en el binario con `iced::font::load(include_bytes!(...))`. Usá los pesos 400/500/600.
- **JetBrains Mono** (SIL OFL 1.1) — reemplaza SF Mono para timecodes. (Alternativa: IBM Plex Mono, OFL.)
- **macOS:** se puede usar la fuente del sistema (SF) para el look nativo, pero para consistencia visual entre plataformas conviene Inter en todos lados. SF Pro **no** se puede embeder (licencia Apple).

### Iconos
- **Lucide** (ISC) — recomendado. Trazo 1.5–1.7 px, consistente con el mockup. Reemplaza SF Symbols.
- Alternativa: **Phosphor** (MIT).
- **SF Symbols no se embebe** en el binario cross-platform (licencia Apple). Si querés SF Symbols solo en macOS, es un extra opcional vía `icon_text`, no una dependencia.

---

## 4. Qué se reemplaza y qué se pierde

| En el mockup | En producción | Se pierde |
|---|---|---|
| SF Pro Display / Text | Inter (OFL) | Métricas exactas: tracking/kerning leves distintos |
| SF Mono | JetBrains Mono (OFL) | Métricas exactas de SF Mono |
| SF Symbols | Lucide (ISC) | Menos iconos; estilo de trazo similar |
| Semáforos macOS | OS nativo (titlebar real) | Nada — es lo correcto |
| Anillos de foco finos | Foco custom en iced | El modelo de foco de macOS no se replica 1:1; requiere estilo manual |

---

## 5. Limitaciones de plataforma

- **iced** usa `cosmic-text` para layout: no replica el fallback multi-fuente de CSS. Definí una fuente por rol y pegala a los pesos.
- Las fuentes embebidas suman ~1–3 MB al binario (Inter + JetBrains Mono). Aceptable para un solo binario nativo.
- El titlebar difiere entre SO (semáforos en macOS, botones en Windows/Linux): esperado, lo dibuja el SO.
- Spinner e indeterminate-progress no son núcleo de iced; usá `iced_aw` o un `Canvas` custom.
- Foco de teclado: iced navega con Tab; los anillos custom hay que estilizarlos en cada control (no hay un focus-ring global).

---

## 6. Accesibilidad

- Contraste AA en todos los pares de texto (verificado sobre `#1E1E1E`).
- Hit target ≥ 32 px (filas de 46 px, botones de 30–36 px, steps de 32 px).
- Foco de teclado visible en todos los controles interactivos.
- `prefers-reduced-motion`: respetar para el spinner y las transiciones (desactivar animaciones).
- Nada depende solo de hover: los estados de selección y error son visibles sin apuntar.
