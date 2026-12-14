# Built-In Circuit Dataset Attribution

All built-in track definitions in `assets/tracks/` are sourced from permissively licensed open-source datasets or official motorsport regulation geometry:

1. **F1 Circuits (`monza.json`, `spa.json`, `monaco.json`)**
   - **Source:** [`bacinger/f1-circuits`](https://github.com/bacinger/f1-circuits) (`it-1922.geojson`, `be-1925.geojson`, `mc-1929.geojson`)
   - **License:** MIT License (Copyright (c) 2019–2025 Tomislav Bacinger)
   - **Processing:** WGS84 `(lon, lat)` coordinates projected to local metric ENU `(x_m, y_m)` meters; resampled in `talos-lapsim` via periodic centripetal Catmull-Rom splines.

2. **Formula Student Competition Tracks (`fsae_autocross.json`, `fsae_endurance.json`)**
   - **Source:** [`papalotis/ft-fsd-path-planning`](https://github.com/papalotis/ft-fsd-path-planning) (`fsg_19_2_laps.json` — Formula Student Germany 2019 Hockenheimring; `fss_19_4_laps.json` — Formula Student Spain 2019 Catalunya, recorded by FaSTTUBe)
   - **License:** MIT License (Copyright (c) 2022 Panagiotis / FaSTTUBe)
   - **Processing:** Single closed-loop centerline extracted from real competition SLAM trajectory logs in metric `(x_m, y_m)`.

3. **FSAE Rulebook Standard Events (`fsae_skidpad.json`, `fsae_accel_75m.json`)**
   - **Source:** Official Formula SAE / Formula Student Rules (18.25 m centerline diameter skidpad circle; 75.0 m standing-start acceleration straight).
