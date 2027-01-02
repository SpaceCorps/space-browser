# Pure rounded background geometry

The earlier matched mobile SpaceCorps homepage Chromium and Space Browser comparison
showed real square-corner buttons/cards where the captured author stylesheet
uses radius declarations (including `:not(pre)>code{...border-radius:var(--radius-selectors)...}`).
This motivates a bounded rounded rectangle reference, not a claim that the
captured rule already paints or that its variable value is supported.

This module implements the flat one-to-four nonnegative px/percentage shorthand
with bounded fixed precision and global overlap reduction from CSS Backgrounds and
Borders Level 3 sections [4.1](https://www.w3.org/TR/css-backgrounds-3/#corner-radii)
and [4.5](https://www.w3.org/TR/css-backgrounds-3/#corner-overlap). The parser admits
leading plus, ASCII case-insensitive px, and unitless zero in its supported
three-decimal syntax. Slash syntax, other units, functions, exponent notation
and negative values are not supported. Percentages resolve per box axis;
normalized radii use 1/256 CSS pixels. Analytic ellipse membership and 4×4
sample coverage are allocation-free bounded reference operations.

The modeled cascade now accepts this flat shorthand as one noninherited
property with the existing CSS-wide/deferred-variable behavior. Independent
corner longhands and unsupported syntax/units remain outside this subset.
Only emitted borderless static solid block/atomic-inline backgrounds (not
root/body, nonvisible overflow, image backgrounds, nondefault clip/opacity or
positioned boxes) may receive optional rounded metadata. At most 4,096
nondefault candidate checks, 256 candidate owners and a final 200,000-command
scan; ambiguous duplicate Fill owners are excluded. Normalization uses the
actual final translated box after layout. The bounded metadata arena is charged
to remaining retained capacity; absence or refusal leaves the original command,
text and geometry unchanged.

Hosts do not yet use this metadata for paint. Hit testing, clipping, resource
eligibility and fetching remain unchanged. Actual host integration must preserve
rectangular resource/hit authority until independently reviewed, charge all 16
sample evaluations per affected pixel (or prove an equivalent bounded native
mask path), and test actual pixels against known geometry and the real matched
viewport. No full-browser fidelity or throughput claim.
