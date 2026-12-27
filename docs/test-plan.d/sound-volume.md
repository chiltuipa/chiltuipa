order: 290
risk: The volume below 100 % changes the level wrongly, adds noise or distortion
test: audioproof `pcm-stage` at 50 %, 23 % (10 % in the full set), compared with the [stored limits](https://github.com/chiltuipa/chiltuipa/blob/main/tools/sound/limits/volume.json) (gain against the curve percent cubed) by `tools/sound/measure.sh`; 100 % stays in the bit-for-bit test
where: the same workflow
state: partial: Ringing, group delay and filter corners are not limited (audioproof reads them through noise). Equaliser, sample-rate changes, ReplayGain and surround are planned ([#113](https://github.com/chiltuipa/chiltuipa/issues/113))
