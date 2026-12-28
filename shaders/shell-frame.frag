// V-Shell unified shell surface with a velocity-driven BlobRect deformation.
// The Dashboard's own widget matrix is mirrored here by inverse-transforming
// the SDF query point. This keeps the panel fill and panel contents in lockstep.
//
// Wobbling panels encode a negative contact depth in their progress slot
// while retracting into the frame. Other progress values retain their meaning.
//
// values[0] = rail width, frame thickness, inner-left radius, inner-right radius
// values[1] = shared surface RGBA, with a negative alpha disabling its shadow
// values[2] = Dashboard x, y, width, height (undeformed layout rectangle)
// values[3] = Dashboard radius, open progress, merge radius, notification width
// values[4] = Dashboard affine deformation matrix: m00, m01, m10, m11
// values[5] = Launcher x, y, width, height
// values[6] = Launcher radius, progress, merge radius, visible notification height
// values[7] = Launcher affine deformation matrix: m00, m01, m10, m11
// values[8] = Status pop-out x, y, width, height
// values[9] = shared left pop-out radius, status progress, merge radius, tray progress
// values[10] = Status pop-out affine deformation matrix: m00, m01, m10, m11
// values[11..12] = Power and right-side controls x, y, width, height
// values[13] = power signal, controls progress, power horizontal stretch, right seam radius
// values[14..15] = tray bounds and affine deformation

float sdRoundedBoxPerCorner(
    vec2 p,
    vec2 halfSize,
    float topLeftRadius,
    float topRightRadius,
    float bottomRightRadius,
    float bottomLeftRadius
) {
    float radius;
    if (p.x < 0.0) {
        radius = (p.y < 0.0) ? topLeftRadius : bottomLeftRadius;
    } else {
        radius = (p.y < 0.0) ? topRightRadius : bottomRightRadius;
    }

    radius = clamp(radius, 0.0, min(halfSize.x, halfSize.y));
    vec2 q = abs(p) - halfSize + vec2(radius);
    return length(max(q, vec2(0.0)))
        + min(max(q.x, q.y), 0.0)
        - radius;
}

float smoothMin(float a, float b, float radius) {
    float k = max(radius, 0.001);
    float h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
    return mix(b, a, h) - k * h * (1.0 - h);
}

// Spread the bend around the transformed footprint's ends. The quintic
// taper matches both the slope and curvature of the flat sections.
float wallSink(float signal, float along, float intoDesktop, float halfSpan, float radius) {
    float inset = min(0.5 * radius, halfSpan);
    float t = clamp((abs(along) - halfSpan + inset) / (2.0 * radius + inset), 0.0, 1.0);
    // Evaluate the complementary quintic directly to retain small values
    // as the taper meets the undeformed border.
    float u = 1.0 - t;
    float edgeWeight = u * u * u * (10.0 + u * (-15.0 + 6.0 * u));
    return max(-signal, 0.0) * edgeWeight
         * (1.0 - smoothstep(0.0, radius, intoDesktop));
}

float mergePanel(float frame, float panel, float radius, float signal) {
    float ordinary = smoothMin(frame, panel, radius);
    if (signal >= 0.0) {
        return ordinary;
    }
    // Caelestia narrows the SDF blend on the face entering the wall and
    // joins it with a circular fillet. Ease into that junction at contact.
    float facing = panel * 4.0;
    float fillet = max(radius, min(frame, facing))
                 - length(max(vec2(radius) - vec2(frame, facing), vec2(0.0)));
    return mix(ordinary, fillet, smoothstep(0.0, 3.0, -signal));
}

bool panelVisible(float signal) {
    return signal < 0.0 || signal > 0.001;
}

const float shadowRadius = 15.0;

// A smooth union can extend its operands by at most one quarter of
// its radius. Leave room for all seven unions and the contour shadow.
// The bounds are uniform across the draw, including during a reversal.
bool clearDesktop(vec2 p, vec2 innerMin, vec2 innerMax) {
    float seam = max(max(values[3].z, values[6].z), max(values[9].z, values[13].w));
    float margin = shadowRadius + 2.0 * seam + max(values[0].z, values[0].w);
    if (panelVisible(values[3].y)) {
        vec4 rect = values[2];
        innerMin.y = max(innerMin.y, rect.y + 0.5 * (rect.w + dot(abs(values[4].zw), rect.zw)));
    }
    if (panelVisible(values[6].y)) {
        vec4 rect = values[5];
        innerMax.y = min(innerMax.y, rect.y + 0.5 * (rect.w - dot(abs(values[7].zw), rect.zw)));
    }
    if (panelVisible(values[9].y)) {
        vec4 rect = values[8];
        innerMin.x = max(innerMin.x, rect.x + 0.5 * (rect.z + dot(abs(values[10].xy), rect.zw)));
    }
    if (panelVisible(values[9].w)) {
        vec4 rect = values[14];
        innerMin.x = max(innerMin.x, rect.x + 0.5 * (rect.z + dot(abs(values[15].xy), rect.zw)));
    }
    if (panelVisible(values[13].x)) {
        innerMax.x = min(innerMax.x, values[11].x + 0.5 * values[11].z * (1.0 - values[13].z));
    }
    if (panelVisible(values[13].y)) {
        innerMax.x = min(innerMax.x, values[12].x);
    }
    innerMin.y = max(innerMin.y, values[0].y + values[6].w);
    return all(greaterThan(p, innerMin + vec2(margin))) &&
           all(lessThan(p, innerMax - vec2(margin)));
}

float shellDistance(vec2 p) {

    float railWidth = values[0].x;
    float frameThickness = values[0].y;
    float innerLeftRadius = values[0].z;
    float innerRightRadius = values[0].w;

    vec4 panel = values[2];
    float panelRadius = values[3].x;
    float progress = values[3].y;
    float mergeRadius = values[3].z;

    // The frame is the complement of its rounded inner opening. The viewport
    // clips the outside, so all four screen corners remain fully covered.
    vec2 innerMin = vec2(railWidth, frameThickness);
    vec2 innerMax = size - vec2(frameThickness);
    if (clearDesktop(p, innerMin, innerMax)) {
        return shadowRadius;
    }
    vec2 innerSize = max(innerMax - innerMin, vec2(1.0));
    vec2 innerCenter = innerMin + innerSize * 0.5;

    float innerDistance = sdRoundedBoxPerCorner(
        p - innerCenter,
        innerSize * 0.5,
        innerLeftRadius,
        innerRightRadius,
        innerRightRadius,
        innerLeftRadius
    );
    float sink = 0.0;
    if (progress < 0.0) {
        float halfSpan = dot(abs(values[4].xy), panel.zw) * 0.5;
        sink = wallSink(progress, p.x - panel.x - panel.z * 0.5, p.y - innerMin.y, halfSpan, mergeRadius);
    }
    vec4 launcher = values[5];
    float launcherProgress = values[6].y;
    if (launcherProgress < 0.0) {
        float halfSpan = dot(abs(values[7].xy), launcher.zw) * 0.5;
        sink = max(sink, wallSink(launcherProgress, p.x - launcher.x - launcher.z * 0.5,
                                  innerMax.y - p.y, halfSpan, values[6].z));
    }
    vec4 statusStyle = values[9];
    for (int i = 0; i < 2; ++i) {
        float signal = i == 0 ? statusStyle.y : statusStyle.w;
        if (signal < 0.0) {
            vec4 rect = i == 0 ? values[8] : values[14];
            vec4 matrix = i == 0 ? values[10] : values[15];
            float halfSpan = dot(abs(matrix.zw), rect.zw) * 0.5;
            sink = max(sink, wallSink(signal, p.y - rect.y - rect.w * 0.5,
                                      p.x - innerMin.x, halfSpan, statusStyle.z));
        }
    }
    float powerSignal = values[13].x;
    if (powerSignal < 0.0) {
        vec4 power = values[11];
        sink = max(sink, wallSink(powerSignal, p.y - power.y - power.w * 0.5,
                                  innerMax.x - p.x, power.w * 0.5 / values[13].z, values[13].w));
    }
    float frameDistance = -innerDistance + sink;
    float shapeDistance = frameDistance;

    if (panelVisible(progress)) {
        vec2 panelSize = panel.zw;
        vec2 panelCenter = panel.xy + panelSize * 0.5;
        vec2 screenDelta = p - panelCenter;

        // Invert the same centered matrix applied to the Dashboard Rectangle.
        // The V-Shell deformer is symmetric: [m00 m01; m01 m11].
        float m00 = values[4].x;
        float m01 = values[4].y;
        float m10 = values[4].z;
        float m11 = values[4].w;
        float determinant = m00 * m11 - m01 * m10;
        determinant = abs(determinant) < 0.0001 ? 1.0 : determinant;

        vec2 panelLocal = vec2(
            (m11 * screenDelta.x - m01 * screenDelta.y) / determinant,
            (-m10 * screenDelta.x + m00 * screenDelta.y) / determinant
        );

        float panelDistance = sdRoundedBoxPerCorner(
            panelLocal,
            panelSize * 0.5,
            0.0,
            0.0,
            panelRadius,
            panelRadius
        );

        shapeDistance = mergePanel(frameDistance, panelDistance, mergeRadius, progress);
    }

    // The Launcher joins the same surface at the bottom perimeter. Its lower
    // edge is aligned with the inner edge of the bottom frame; square lower
    // corners allow the SDF union to form a continuous bridge back to the rail.
    if (panelVisible(launcherProgress)) {
        vec2 launcherSize = launcher.zw;
        vec2 launcherCenter = launcher.xy + launcherSize * 0.5;
        vec2 launcherDelta = p - launcherCenter;

        float lm00 = values[7].x;
        float lm01 = values[7].y;
        float lm10 = values[7].z;
        float lm11 = values[7].w;
        float launcherDeterminant = lm00 * lm11 - lm01 * lm10;
        launcherDeterminant = abs(launcherDeterminant) < 0.0001
            ? 1.0
            : launcherDeterminant;

        vec2 launcherLocal = vec2(
            (lm11 * launcherDelta.x - lm01 * launcherDelta.y) / launcherDeterminant,
            (-lm10 * launcherDelta.x + lm00 * launcherDelta.y) / launcherDeterminant
        );

        float launcherRadius = values[6].x;
        float launcherDistance = sdRoundedBoxPerCorner(
            launcherLocal,
            launcherSize * 0.5,
            launcherRadius,
            launcherRadius,
            0.0,
            0.0
        );

        shapeDistance = mergePanel(shapeDistance, launcherDistance, values[6].z, launcherProgress);
    }

    // Status and tray pop-outs share the rail connection and exposed corner
    // radius. The status panel also joins the frame along its bottom edge.
    for (int i = 0; i < 2; ++i) {
        float progress = i == 0 ? statusStyle.y : statusStyle.w;
        if (!panelVisible(progress)) {
            continue;
        }
        vec4 statusPanel = i == 0 ? values[8] : values[14];
        vec4 deformation = i == 0 ? values[10] : values[15];
        vec2 statusSize = statusPanel.zw;
        vec2 statusCenter = statusPanel.xy + statusSize * 0.5;
        vec2 statusDelta = p - statusCenter;

        float sm00 = deformation.x;
        float sm01 = deformation.y;
        float sm10 = deformation.z;
        float sm11 = deformation.w;
        float statusDeterminant = sm00 * sm11 - sm01 * sm10;
        statusDeterminant = abs(statusDeterminant) < 0.0001
            ? 1.0
            : statusDeterminant;

        vec2 statusLocal = vec2(
            (sm11 * statusDelta.x - sm01 * statusDelta.y) / statusDeterminant,
            (-sm10 * statusDelta.x + sm00 * statusDelta.y) / statusDeterminant
        );

        float statusRadius = statusStyle.x;
        float statusDistance = sdRoundedBoxPerCorner(
            statusLocal,
            statusSize * 0.5,
            0.0,
            statusRadius,
            i == 0 ? 0.0 : statusRadius,
            0.0
        );
        shapeDistance = mergePanel(shapeDistance, statusDistance, statusStyle.z, progress);
    }

    for (int i = 0; i < 2; ++i) {
        float signal = values[13][i];
        if (!panelVisible(signal)) {
            continue;
        }
        vec4 rightPanel = values[11 + i];
        vec2 halfSize = rightPanel.zw * 0.5;
        float stretch = i == 0 ? values[13].z : 1.0;
        vec2 local = (p - rightPanel.xy - halfSize) * vec2(1.0 / stretch, stretch);
        float radius = values[6].x;
        float rightDistance = sdRoundedBoxPerCorner(
            local,
            halfSize,
            radius, 0.0, 0.0, radius
        );
        shapeDistance = mergePanel(shapeDistance, rightDistance, values[13].w, signal);
    }

    // The notification extends down from the top and stays joined to the right frame.
    if (values[6].w > 0.001) {
        vec2 notificationSize = vec2(values[3].w, values[6].w) + vec2(frameThickness);
        vec2 notificationHalf = notificationSize * 0.5;
        vec2 notificationCenter = vec2(size.x - notificationHalf.x, notificationHalf.y);
        float notificationDistance = sdRoundedBoxPerCorner(
            p - notificationCenter,
            notificationHalf,
            0.0, 0.0, 0.0, values[6].x
        );
        shapeDistance = smoothMin(shapeDistance, notificationDistance, values[13].w);
    }

    return min(shapeDistance, shadowRadius);
}

void main() {
    // Evaluate derivatives outside the fast path so adjacent fragments
    // always participate, including the ones in the transparent interior.
    float shapeDistance = shellDistance(uv * size);
    vec4 surface = values[1];
    // Estimate coverage across a full framebuffer pixel, centered on the
    // contour so shallow slopes receive fractional coverage on both sides.
    float pixelWidth = max(fwidth(shapeDistance), 0.0001);
    float coverage = clamp(0.5 - shapeDistance / pixelWidth, 0.0, 1.0);
    float shadowAlpha = 0.0;
    if (surface.a > 0.0) {
        // Approximate the edge profile of Caelestia's MultiEffect at blurMax 15.
        const float shadowHalfOpacityDistance = 2.0;
        const float shadowOpacity = 0.24;
        float shadowDistance = max(shapeDistance, 0.0);
        float shadow = exp2(-shadowDistance / shadowHalfOpacityDistance)
            * (1.0 - smoothstep(12.0, shadowRadius, shadowDistance));
        shadowAlpha = shadowOpacity * shadow * (1.0 - coverage);
    }
    float fillAlpha = abs(surface.a) * coverage;
    float alpha = fillAlpha + shadowAlpha;
    // Amane expects straight alpha after the independently colored layers are combined.
    vec3 rgb = surface.rgb * fillAlpha / max(alpha, 0.0001);
    color = vec4(rgb, alpha);
}
