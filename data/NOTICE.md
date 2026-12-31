# WHATWG entity mapping attribution

The file `whatwg-entities.json` is the official HTML Living Standard named character reference table, retrieved 2026-12-31 from <https://html.spec.whatwg.org/entities.json>. Normative reference: <https://html.spec.whatwg.org/multipage/named-characters.html>. SHA-256: `d741d877ac77c4194c4ad526b5b4a19aef8dfe411ab840a466891cdbb9f362e6`. It contains 2,231 names, including legacy no-semicolon entries.

Copyright © WHATWG (Apple, Google, Mozilla, Microsoft). The published Standard is under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/); incorporated source portions use BSD 3-Clause under the [WHATWG IPR policy](https://whatwg.org/ipr-policy). The generated Rust table incorporates only these normative names and code points. See BSD-3-Clause.txt for its source-code license. No Standard prose is bundled.

Regenerate offline with `python scripts/generate_entities.py`; the generated table records the source hash. The parser itself has no runtime dependency on Python, the JSON file or network.
