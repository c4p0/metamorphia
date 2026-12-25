# 0001. Rust en el núcleo y en la capa OFX

Estado: aceptado, 2026-12-25

**Decisión.** Todo en Rust. La capa OFX usa la ABI C de OpenFX con bindings generados de los
headers 1.5.1. No hay shim C++.

**Evidencia.** `metamorphia-ofx` (un invert) carga y renderiza en Natron 2.5.0 y en el build
semanal 2.6 del 2026-12-20 (df34ac2), en Linux. La salida difiere del inverso esperado en 1 nivel
de 8 bits como máximo. `tests/natron/smoke.sh` lo repite.

**Consecuencias**
- `unsafe` solo existe en `metamorphia-ofx`; los demás crates lo prohíben.
- Ningún perfil puede usar `panic = "abort"`: los callbacks dependen de `catch_unwind`.
- NatronRenderer 2.5.0 termina con SIGSEGV al cerrar tras un script con `-t`, también sin este
  plugin. La prueba juzga la imagen, no el código de salida.
- Pendiente para la Fase 3: probar `row_bytes` negativo, Windows y macOS.
