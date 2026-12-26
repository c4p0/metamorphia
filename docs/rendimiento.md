# Rendimiento

Medido el 2026-12-25 en un Ryzen 9 9900X (24 hilos) y una RTX 5070 (driver 620.70.10), Linux, perfil
release. Medianas de criterion en ms por fotograma, con 100 puntos. "Antes" es el commit a1c7729.

| Fotograma | Antes, CPU | CPU, 1 hilo | CPU, 24 hilos | GPU |
|---|---|---|---|---|
| 1080p, preview | 175,1 | 92,2 | 9,3 | 3,0 |
| 1080p, final | 313,1 | 287,5 | 23,7 | 16,0 |
| 4K, preview | 711 | no medido | 33,8 | 10,5 |
| 4K, final | 1258 | no medido | 89,3 | 77,4 |

- Preview: bilineal, rejilla de 8 px. Final: bicúbico, rejilla de 4 px.
- La GPU incluye el cálculo de las rejillas en la CPU; en los fotogramas finales, también la lectura
  de vuelta. Subir una imagen cuesta 2,0 ms en 1080p y 15,6 ms en 4K, una sola vez por imagen.

| Puntos (CPU, 24 hilos, 1080p) | 10 | 50 | 100 | 200 |
|---|---|---|---|---|
| Resolver la TPS | 0,001 | 0,023 | 0,119 | 0,709 |
| Rejillas, 4 px (incluye resolver) | 3,4 | 6,3 | 10,0 | 17,7 |
| Preview | 7,1 | 8,2 | 9,3 | 12,0 |
| Final | 17,0 | 19,8 | 23,7 | 31,5 |

**Export 4K con la CLI** (5 fotogramas, 100 puntos, una ejecución): de 8,6 s a 1,7 s. Memoria máxima:
de 553 a 544 MiB.

**Calidad**
- Error de la rejilla frente al warp exacto (1080p, 100 puntos, bicúbico): PSNR de 69,9 dB con 4 px y
  de 57,4 dB con 8 px.
- Diferencia máxima entre GPU y CPU en la prueba de paridad: 0,0017, con valores de 0 a 3.

**Repetir**

```sh
cargo bench -p metamorphia-core
RAYON_NUM_THREADS=1 cargo bench -p metamorphia-core
cargo bench -p metamorphia-gpu
cargo run --release -p metamorphia-core --example lattice_error
```

## Plug-in en Natron 2.6 (Fase 3)

Tiempo por fotograma de lector en caché, morph, recorte a 16 x 16 y escritura; 100 puntos, bicúbico,
mediana de 17 fotogramas, dos rondas. "Al inicio" es la primera versión del plug-in, que copiaba el resultado.

| ms | CPU, al inicio | CPU | Prototipo OpenCL |
|---|---|---|---|
| 1080p | 45-48 | 42 | 40 |
| 4K | 165 | 154-155 | 156 |

## Optimizaciones tras la auditoría (2026-12-26)

Mismo equipo, 100 puntos. Los resultados son idénticos bit a bit a los anteriores (27 fotogramas en PNG, TIFF y EXR).
Sustituyen a las cifras de CPU de arriba.

| ms | Antes | Ahora |
|---|---|---|
| Rejillas, 1080p, 4 px | 10,3 | 6,6 |
| 1080p, preview / final | 9,3 / 23,7 | 8,3 / 20,6 |
| 4K, preview / final | 37 / 91 | 30 / 77,5 |
| Guardar 4K: PNG / TIFF / EXR | 270 / 130 / 193 | 140 / 25 / 166 |
| Leer 4K: PNG / TIFF | 271 / 123 | 141 / 40 |

**Export 4K con la CLI** (25 fotogramas PNG, dos ejecuciones): de 8,6 s a 2,4 s. Se escriben varios fotogramas a la vez,
así que la memoria máxima sube de 0,6 a 1,5 GB; el número se limita para no pasar de unos 2 GiB en fotogramas.

- Las rejillas de A y B comparten los logaritmos, y cada fotograma exportado las calcula una sola vez.
- La conversión de color al leer y guardar usa todos los hilos.
