"""The trim-18-to-6 experiment is standalone (not on the real path). Pin its table."""
import runpy
from pathlib import Path

import w4roman_compiler as w4


def test_trim_experiment_script_reports_lossy_cases_and_real_path_stays_exact(capsys):
    script = Path(__file__).resolve().parents[2] / "scripts" / "trim18_to_6_experiment.py"
    runpy.run_path(str(script), run_name="__main__")
    out = capsys.readouterr().out
    # 1 wei, just-under-micro, and 0.0000001 ETH all become zero
    assert "1 wei" in out and "100%" in out and "yes" in out
    assert "999999999999 wei" in out
    assert "0.0000001 ETH" in out
    # the messy 18-dec amount loses the last 12 digits, not the whole payment
    assert "123456000000000000" in out
    assert "789012345678" in out
    assert "rounds to zero" in out
    # 1 ETH is unchanged (trailing zeros only)
    assert "1000000000000000000" in out
    # The real compiler still keeps exact wei and refuses extra precision.
    assert w4.to_units("0.123456789012345678", 18) == 123456789012345678
    assert w4.format_units(123456789012345678, 18) == "0.123456789012345678"
