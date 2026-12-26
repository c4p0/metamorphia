# 0002. Licencia

Estado: aceptado, 2026-12-26. Sustituye a la propuesta inicial, MIT OR Apache-2.0.

**Decisión.** AGPL-3.0-or-later para todo el código propio. Quien distribuya MetaMorphia, o deje usar por red una
versión modificada, tiene que ofrecer el código fuente con la misma licencia.

**Consecuencias**
- Las dependencias siguen siendo permisivas, y `cargo deny` lo comprueba en la CI.
- EffectCraft es MIT OR Apache-2.0: no puede incorporar este código sin aceptar la AGPL o recibir otra
  licencia del titular. Mientras todo el código sea de un solo titular, puede dar esa licencia aparte.
- Por eso, antes de aceptar contribuciones externas hay que decidir con qué condiciones se reciben.
- Quedan fuera los headers de OpenFX (BSD-3-Clause) y las fotos de `docs/demo` (dominio público).
