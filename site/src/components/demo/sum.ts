// Sums typed into Spotlight, by the same rules as src/calc.rs.
export function calculate(typed: string): string | null {
  const text = typed.replace(/\s/g, '').replace(/[×xX]/g, '*').replace(/÷/g, '/').replace(/,/g, '.');
  if (text.length > 200 || !/\d/.test(text) || !/[+\-*/^%(]/.test(text)) return null;
  let at = 0;
  const eat = (c: string) => text[at] === c && !!++at;

  function expression(): number {
    let value = term();
    for (;;) {
      if (eat('+')) value += term();
      else if (eat('-')) value -= term();
      else return value;
    }
  }
  function term(): number {
    let value = power();
    for (;;) {
      if (eat('*')) value *= power();
      else if (eat('/')) value /= power();
      // "50%" alone is a percentage; "7 % 3" a remainder
      else if (eat('%')) value = /[\d(.]/.test(text[at] ?? '') ? value % power() : value / 100;
      else return value;
    }
  }
  function power(): number {
    const base = unary();
    if (!eat('^')) return base;
    const by = power();
    // JavaScript makes NaN ** 0 a 1
    return Number.isNaN(base) ? NaN : base ** by;
  }
  function unary(): number {
    if (eat('-')) return -unary();
    if (eat('+')) return unary();
    if (eat('(')) {
      const value = expression();
      // A sum still being typed may not have closed its brackets yet
      eat(')');
      return value;
    }
    const digits = /^[\d.]+/.exec(text.slice(at))?.[0] ?? '';
    at += digits.length;
    return digits ? Number(digits) : NaN;
  }

  const value = expression();
  if (at !== text.length || !Number.isFinite(value)) return null;
  return Number.isInteger(value) ? BigInt(value).toString() : value.toFixed(10).replace(/\.?0+$/, '');
}
