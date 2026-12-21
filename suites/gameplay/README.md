# Frozen gameplay inputs

[inputs.json](inputs.json) lists the 25 standard routes. Each entry pins a
cartridge filename and a recording checksum, not expected emulator output.
Keep these files private under `.retroflux/gameplay/standard/`:

- `roms/<cart>` — the original unmodified `.p8.png` named in the entry
- `recordings/<id>.rfr` — the corresponding frozen digital P1 input recording

The replay tools use Retroflux Lab to read recordings and verify that each
recording belongs to the supplied cart. `tools/game_audio.py` also checks the
recording checksum against the selected route. No reference core or Lab
project configuration is required.

See [official capture](../../docs/official-capture.md) for setup, commands
and measurement limits. A valid input is not evidence of a matching replay.
