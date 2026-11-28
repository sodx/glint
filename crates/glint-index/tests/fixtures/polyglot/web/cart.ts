import { total } from './total';

export function renderCart(items: number[]): string {
  return total(items).toFixed(2);
}
