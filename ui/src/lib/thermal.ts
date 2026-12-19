// Temperature thresholds depend on where the sensor sits: skin and battery temperatures hurt the user
// at 40-45 °C, while silicon (CPU, GPU, DDR, PMIC...) is fine up to 60 °C and only worrying near 80 °C.

export type ThermalKind = 'surface' | 'chip';

const SURFACE = /skin|batt|bms|xo-therm|quiet|case|shell|back|front|charg|chg|usb|wireless|conn-therm|cover/i;

export const kindOf = (name: string): ThermalKind => (SURFACE.test(name) ? 'surface' : 'chip');

/** [yellow, red] in °C. */
export const LIMITS: Record<ThermalKind, [number, number]> = {
  surface: [40, 45],
  chip: [60, 80],
};

export function tempColor(kind: ThermalKind, c: number | null | undefined): string {
  if (c == null) return 'var(--accent)';
  const [warn, hot] = LIMITS[kind];
  return c >= hot ? 'var(--danger)' : c >= warn ? 'var(--expert)' : 'var(--accent)';
}
