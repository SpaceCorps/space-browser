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

The desktop browser's CPU content painter can consume exact rounded Fill
metadata. It maps the reference shape to the actual physical pixel box
(including DPI and page zoom), uses the existing rectangular fill for interior
spans, and evaluates the fixed 4×4 sample lattice only inside conservative
corner boxes. The frame has an independent 4 Mi-sample rounded-mask budget;
every corner sample is charged, overlapping corner bounds may overcount, and
budget or geometry refusal falls back to the original rectangle before any
rounded pixels are painted. Partial alpha uses existing Canvas blending.
Chrome and the separate trusted-fixture painter are unchanged.

Android can consume the same exact final Fill metadata as an optional v7
tail after the complete v6 command and link tables. A row is the original
command index and eight 1/256 CSS-pixel radius values; at most 256 rows and
9,220 bytes fit within the existing 1 MiB packet bound. Optional painted
boxes are limited to 2,048 CSS pixels per axis and 1,048,576 CSS square
pixels; larger boxes retain their rectangle. If the optional
metadata cannot fit, a valid original v6 rectangular packet is retained
(partial admitted rows are permitted in v7). The bounded Java parser
requires exact count/length, sorted unique Fill indices, positive box
geometry, paired finite radius axes and the original normalization limits.
v5/v6 packets retain their original rectangle behavior and v6/v7 image
mapping remains identical. The adjusted Android Canvas uses a fixed
four-corner anti-aliased Path for admitted fills only, respecting the
existing caller clip. Its edge sampling is Android's native rasterization,
not a claim of identical desktop 4×4 sample values or exact native Path
allocation size. No new resource or hit-test policy is introduced.

Hit testing, clipping, resource eligibility and fetching remain unchanged.
The native subset requires actual pixel fixtures and matched viewport
verification; no full-browser fidelity or throughput claim.
