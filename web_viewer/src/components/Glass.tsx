// Thin wrappers around Glisse so liquid-glass styling is isolated in one
// place (easy to theme/swap; fallbacks live in styles/app.css).
import { Button, Glass, Progress, Spinner } from 'glisse';
import type { ButtonHTMLAttributes, HTMLAttributes, ReactNode } from 'react';

export function Panel({
  className = '',
  children,
  ...rest
}: HTMLAttributes<HTMLDivElement> & { children?: ReactNode }) {
  return (
    <Glass className={`atrain-glass atrain-panel p-4 ${className}`} {...rest}>
      {children}
    </Glass>
  );
}

export function GlassButton(props: ButtonHTMLAttributes<HTMLButtonElement>) {
  return <Button {...props} />;
}

export function GlassLink({
  className = '',
  children,
  ...rest
}: HTMLAttributes<HTMLAnchorElement> & { href: string; children?: ReactNode }) {
  return (
    <a
      className={`atrain-glass inline-flex items-center gap-1.5 rounded-full border px-3 py-1.5 text-sm transition hover:opacity-90 ${className}`}
      style={{ background: 'var(--atrain-card)', borderColor: 'var(--atrain-border)' }}
      {...rest}
    >
      {children}
    </a>
  );
}

export { Button, Glass, Progress, Spinner };
