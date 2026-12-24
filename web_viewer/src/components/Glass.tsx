// Thin wrappers around Glisse so liquid-glass styling is isolated in one
// place (easy to theme/swap; fallbacks live in styles/app.css).
import { Button, Glass, Progress, Spinner } from 'glisse';
import type { HTMLAttributes, ReactNode } from 'react';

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

export { Button, Glass, Progress, Spinner };
