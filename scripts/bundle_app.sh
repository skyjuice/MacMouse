#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_NAME="MacMouse"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT_DIR/Cargo.toml" | head -n 1)"
BUNDLE_DIR="$ROOT_DIR/target/bundle/${APP_NAME}.app"
CONTENTS_DIR="$BUNDLE_DIR/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"
ICONSET_DIR="$ROOT_DIR/target/bundle/${APP_NAME}.iconset"
BASE_PNG="$ROOT_DIR/target/bundle/${APP_NAME}_1024.png"

if [[ "${1:-}" != "--skip-build" ]]; then
  echo "==> Building release binary..."
  cargo build --release --manifest-path "$ROOT_DIR/Cargo.toml"
fi

echo "==> Assembling ${BUNDLE_DIR}..."
rm -rf "$BUNDLE_DIR" "$ICONSET_DIR" "$BASE_PNG"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR" "$ICONSET_DIR"

cp "$ROOT_DIR/target/release/macmouse" "$MACOS_DIR/macmouse"
chmod +x "$MACOS_DIR/macmouse"

echo "==> Generating Liquid Glass MacMouse app icon (.icns)..."
# Inspired by MacBar's luminous Liquid Glass squircle icon family:
# Apple superellipse (n=5), obsidian-sapphire-cobalt caustic glow, bright glass meniscus rim,
# floating frosted translucent mouse silhouette, delicate split button seam, and glowing cyan scroll jewel.
python3 - "$BASE_PNG" <<'PYEOF'
import math, struct, sys, zlib

out_path = sys.argv[1]
size = 1024

def clamp(v, lo=0.0, hi=1.0):
    return lo if v < lo else (hi if v > hi else v)

def smoothstep(edge0, edge1, x):
    t = clamp((x - edge0) / (edge1 - edge0))
    return t * t * (3.0 - 2.0 * t)

def sd_rounded_box(px, py, bx, by, r):
    qx = abs(px) - bx + r
    qy = abs(py) - by + r
    return math.hypot(max(qx, 0.0), max(qy, 0.0)) + min(max(qx, qy), 0.0) - r

def sd_capsule(px, py, ax, ay, bx, by, r):
    pax, pay = px - ax, py - ay
    bax, bay = bx - ax, by - ay
    h = clamp((pax * bax + pay * bay) / (bax * bax + bay * bay))
    return math.hypot(pax - bax * h, pay - bay * h) - r

raw = bytearray()
inv_s = 2.0 / (size - 1)

for y in range(size):
    raw.append(0)
    ny = y * inv_s - 1.0
    for x in range(size):
        nx = x * inv_s - 1.0

        # Apple superellipse squircle mask (n = 5) — exact sibling geometry to MacBar
        r_sq = (abs(nx) ** 5 + abs(ny) ** 5) ** 0.2
        if r_sq > 0.915:
            raw.extend((0, 0, 0, 0))
            continue

        edge_alpha = clamp((0.905 - r_sq) / 0.014)

        # Deep sapphire-cobalt Liquid Glass backdrop
        ty = (ny + 1.0) * 0.5
        tx = (nx + 1.0) * 0.5
        r = 18.0 + 24.0 * (1.0 - ty) + 18.0 * (1.0 - tx)
        g = 34.0 + 58.0 * (1.0 - ty) + 28.0 * tx
        b = 72.0 + 108.0 * (1.0 - ty) + 56.0 * (1.0 - tx)

        # Luminous cyan top-left & periwinkle-violet bottom-right inner caustic blooms (MacBar DNA)
        d1 = math.hypot(nx + 0.26, ny + 0.34)
        d2 = math.hypot(nx - 0.32, ny - 0.28)
        glow1 = math.exp(-d1 * d1 * 3.5)
        glow2 = math.exp(-d2 * d2 * 3.0)
        r += 54.0 * glow1 + 98.0 * glow2
        g += 172.0 * glow1 + 78.0 * glow2
        b += 218.0 * glow1 + 204.0 * glow2

        # Soft upper glass meniscus sheen
        sheen = smoothstep(0.05, -0.82, ny) * 0.16
        r += 220.0 * sheen
        g += 238.0 * sheen
        b += 255.0 * sheen

        # Crisp Liquid Glass specular rim around squircle bezel
        if r_sq > 0.835:
            rim = max(0.0, 1.0 - abs(r_sq - 0.878) / 0.032)
            rim_bias = 0.42 + 0.58 * max(0.0, -ny * 0.85 - nx * 0.25)
            rim_s = rim * rim_bias
            r += 188.0 * rim_s
            g += 222.0 * rim_s
            b += 252.0 * rim_s

        # Center floating frosted-glass mouse silhouette
        # Subtle soft drop shadow beneath mouse body
        d_shadow = sd_rounded_box(nx - 0.015, ny - 0.045, 0.305, 0.455, 0.295)
        if d_shadow < 0.10:
            sh = (1.0 - smoothstep(-0.02, 0.10, d_shadow)) * 0.32
            r *= (1.0 - sh)
            g *= (1.0 - sh)
            b *= (1.0 - sh)

        # Main rounded mouse shell
        d_mouse = sd_rounded_box(nx, ny, 0.305, 0.455, 0.295)
        mouse_fill = 1.0 - smoothstep(-0.006, 0.006, d_mouse)
        if mouse_fill > 0.0:
            # Translucent frosted glass interior (echoing MacBar's floating glass pill)
            inner_top = smoothstep(0.35, -0.45, ny)
            fr = r * 0.46 + 220.0 * (0.18 + 0.16 * inner_top)
            fg = g * 0.46 + 236.0 * (0.21 + 0.16 * inner_top)
            fb = b * 0.46 + 255.0 * (0.26 + 0.15 * inner_top)
            r = r * (1.0 - mouse_fill) + fr * mouse_fill
            g = g * (1.0 - mouse_fill) + fg * mouse_fill
            b = b * (1.0 - mouse_fill) + fb * mouse_fill

            # Subtle horizontal click-button deck curve & vertical split seam (top half)
            deck_y = -0.04 + 0.07 * (nx * nx) / 0.093
            d_deck = abs(ny - deck_y)
            if d_deck < 0.018:
                line_a = (1.0 - smoothstep(0.004, 0.018, d_deck)) * 0.34 * mouse_fill
                r = r * (1.0 - line_a) + 230.0 * line_a
                g = g * (1.0 - line_a) + 245.0 * line_a
                b = b * (1.0 - line_a) + 255.0 * line_a

            if ny < deck_y:
                d_split = abs(nx)
                if d_split < 0.016:
                    sp_a = (1.0 - smoothstep(0.003, 0.016, d_split)) * 0.38 * mouse_fill
                    r = r * (1.0 - sp_a) + 230.0 * sp_a
                    g = g * (1.0 - sp_a) + 245.0 * sp_a
                    b = b * (1.0 - sp_a) + 255.0 * sp_a

        # Crisp luminous white-cyan mouse outline rim
        outline_dist = abs(d_mouse + 0.008)
        outline_a = 1.0 - smoothstep(0.014, 0.025, outline_dist)
        if outline_a > 0.0:
            r = r * (1.0 - outline_a) + 236.0 * outline_a
            g = g * (1.0 - outline_a) + 248.0 * outline_a
            b = b * (1.0 - outline_a) + 255.0 * outline_a

        # Luminous glowing cyan-to-emerald scroll wheel jewel (inspired by MacBar's glowing bars!)
        d_wheel = sd_capsule(nx, ny, 0.0, -0.275, 0.0, -0.135, 0.046)
        # Smoothly tapered halo around the scroll wheel (zero hard cutoff ring)
        if d_wheel < 0.26:
            wh_glow = math.exp(-max(0.0, d_wheel) * 14.0) * (1.0 - smoothstep(0.12, 0.26, d_wheel)) * 0.50
            r += 56.0 * wh_glow
            g += 225.0 * wh_glow
            b += 255.0 * wh_glow

        wheel_a = 1.0 - smoothstep(-0.006, 0.006, d_wheel)
        if wheel_a > 0.0:
            wt = clamp((ny + 0.32) / 0.24)
            wr = 92.0 * (1.0 - wt) + 84.0 * wt
            wg = 228.0 * (1.0 - wt) + 245.0 * wt
            wb = 255.0 * (1.0 - wt) + 190.0 * wt
            # Specular highlight pill on top of scroll wheel
            spec = smoothstep(0.04, -0.02, nx) * smoothstep(-0.14, -0.28, ny) * 0.45
            wr = min(255.0, wr + 255.0 * spec)
            wg = min(255.0, wg + 255.0 * spec)
            wb = min(255.0, wb + 255.0 * spec)
            r = r * (1.0 - wheel_a) + wr * wheel_a
            g = g * (1.0 - wheel_a) + wg * wheel_a
            b = b * (1.0 - wheel_a) + wb * wheel_a

        # Two subtle glowing side-button accent pips on the left rim (gaming/MacMouse signature)
        for sy, col in [(-0.06, (92.0, 225.0, 255.0)), (0.09, (192.0, 155.0, 255.0))]:
            d_pip = sd_capsule(nx, ny, -0.335, sy - 0.042, -0.335, sy + 0.042, 0.022)
            pip_a = 1.0 - smoothstep(-0.005, 0.006, d_pip)
            if pip_a > 0.0:
                r = r * (1.0 - pip_a) + col[0] * pip_a
                g = g * (1.0 - pip_a) + col[1] * pip_a
                b = b * (1.0 - pip_a) + col[2] * pip_a

        raw.extend((
            int(clamp(r, 0.0, 255.0)),
            int(clamp(g, 0.0, 255.0)),
            int(clamp(b, 0.0, 255.0)),
            int(clamp(edge_alpha * 255.0, 0.0, 255.0)),
        ))

def chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xffffffff)

ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(raw), 6)) + chunk(b"IEND", b"")
with open(out_path, "wb") as f:
    f.write(png)
PYEOF

for sz in 16 32 128 256 512; do
  sips -z $sz $sz "$BASE_PNG" --out "$ICONSET_DIR/icon_${sz}x${sz}.png" >/dev/null
  sz2=$((sz * 2))
  if [[ "$sz2" -eq 1024 ]]; then
    cp "$BASE_PNG" "$ICONSET_DIR/icon_${sz}x${sz}@2x.png"
  else
    sips -z $sz2 $sz2 "$BASE_PNG" --out "$ICONSET_DIR/icon_${sz}x${sz}@2x.png" >/dev/null
  fi
done

# Pack with Apple's official iconutil so every size (including 16x16 & 32x32 in System Settings → Login Items)
# uses valid macOS ICNS chunk formats & TOC with zero decoding artifacts.
/usr/bin/iconutil -c icns "$ICONSET_DIR" -o "$RESOURCES_DIR/AppIcon.icns"

rm -rf "$ICONSET_DIR" "$BASE_PNG"

cat > "$CONTENTS_DIR/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>MacMouse</string>
    <key>CFBundleExecutable</key>
    <string>macmouse</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>com.macmouse.app</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>MacMouse</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.utilities</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSPrincipalClass</key>
    <string>NSApplication</string>
    <key>NSInputMonitoringUsageDescription</key>
    <string>MacMouse uses Input Monitoring only when you enable Raw HID observation in the Button Tester to display raw hardware button codes for extra mouse buttons.</string>
    <key>NSAccessibilityUsageDescription</key>
    <string>MacMouse uses Accessibility only when you enable live gaming button remapping or independent scroll axis transforms.</string>
</dict>
</plist>
PLIST

SIGN_IDENTITY="${APPLE_SIGN_IDENTITY:-}"
if [[ -z "$SIGN_IDENTITY" ]]; then
  SIGN_IDENTITY="$(security find-identity -v -p codesigning 2>/dev/null | sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | head -n 1 || true)"
fi

if [[ -n "$SIGN_IDENTITY" ]]; then
  echo "==> Signing ${BUNDLE_DIR} with Developer ID + Hardened Runtime (${SIGN_IDENTITY})..."
  codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$MACOS_DIR/macmouse"
  codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$BUNDLE_DIR"
else
  echo "==> Ad-hoc signing ${BUNDLE_DIR} (no Developer ID Application certificate found)..."
  codesign --force --deep --sign - "$BUNDLE_DIR" >/dev/null 2>&1 || true
fi

echo "==> Built app bundle: ${BUNDLE_DIR}"
ls -lh "$MACOS_DIR/macmouse" "$RESOURCES_DIR/AppIcon.icns" "$CONTENTS_DIR/Info.plist"
