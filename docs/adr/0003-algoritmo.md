# 0003. Thin-plate splines con warp inverso

Estado: aceptado, 2026-12-25

**Decisión.** Para cada `t` se interpolan los puntos y se ajustan dos TPS inversos con una sola
factorización. El campo se evalúa en una rejilla y se interpola.

**Detalles**
- Se modela el desplazamiento. Con 0, 1, 2 o más puntos en línea, el polinomio omite las
  direcciones que los puntos no determinan, así que no hay caso singular.
- Los puntos que coinciden en un `t` se fusionan y promedian: dos rasgos que se cruzan no rompen el render.
- Rejilla de 4 px por defecto y 8 px para preview. El plan suponía menos de 0,1 px con 8 px y no se
  cumple junto a los puntos. Con 4 px y 40 puntos en 1080p: 0,01 px en el 99 % de los píxeles y
  0,3 px en el peor caso.

**Límites conocidos**
- TPS puede plegar la imagen; `MorphWarps::folds` lo detecta y la CLI avisa.
- Por defecto se fijan 8 tramos por lado (`PinMode::Edges`). Con solo las esquinas, los bordes se curvan y se ve una franja repetida.
- Al reducir mucho una zona no hay filtrado y puede aparecer aliasing.
- Los perfiles ICC se ignoran.
