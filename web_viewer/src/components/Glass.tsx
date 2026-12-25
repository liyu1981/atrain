// App-wide control/panel seam (doc/liquidglass-migration-plan.md phase 1).
// Buttons render the liquidglass GlassButton; panels and layout boxes are
// plain elements (`.atrain-panel`) — glass is for controls, not containers.
// Progress/Spinner have no liquidglass equivalent and stay plain CSS, so the
// old `glisse` dependency can be removed once views stop importing it.
import type { HTMLAttributes, ReactNode } from 'react';
import { GlassButton, type GlassButtonProps } from '@/components/liquid-glass';

// The seam keeps glisse's Button API (variant/size/destructive/loading);
// everything else is whatever GlassButton itself accepts.
type ButtonProps = Omit<
  GlassButtonProps,
  'material' | 'surface' | 'size' | 'icon' | 'iconPosition' | 'tint' | 'pull' | 'asChild' | 'tempo'
> & {
  variant?: 'filled' | 'glass';
  size?: 'sm' | 'md';
  destructive?: boolean;
  loading?: boolean;
};

export function Button({
  variant = 'glass',
  size = 'md',
  destructive = false,
  loading = false,
  className = '',
  children,
  disabled,
  ...rest
}: ButtonProps) {
  const tintClass = destructive
    ? 'bg-red-600 text-white'
    : variant === 'filled'
      ? 'bg-[var(--atrain-ribbon)] text-[var(--atrain-bg)]'
      : '';
  return (
    <GlassButton
      material={variant === 'filled' || destructive ? 'tinted' : 'clear'}
      size={size}
      className={`${tintClass} ${className}`}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      {...rest}
    >
      {loading ? (
        <span
          aria-hidden="true"
          className="inline-block size-3.5 animate-spin rounded-full border-2 border-current border-t-transparent"
        />
      ) : null}
      {children}
    </GlassButton>
  );
}

// Layout box: plain panel, no glass (the kit's layout rule — panels hold
// content, controls get the glass).
export function Panel({
  className = '',
  children,
  ...rest
}: HTMLAttributes<HTMLDivElement> & { children?: ReactNode }) {
  return (
    <div className={`atrain-panel p-4 ${className}`} {...rest}>
      {children}
    </div>
  );
}

// Plain surface passthrough: `Glass` was a glisse glass container, but every
// current use is a layout box (session panes, cards, lists), so it renders
// as a plain element. Callers keep passing their own classes.
export function Glass({
  children,
  ...rest
}: HTMLAttributes<HTMLDivElement> & { children?: ReactNode }) {
  return <div {...rest}>{children}</div>;
}

export function Spinner({ className = '' }: { className?: string }) {
  return (
    <span
      aria-hidden="true"
      className={`inline-block size-3.5 animate-spin rounded-full border-2 border-current border-t-transparent ${className}`}
    />
  );
}

export function Progress({
  value = 0,
  max = 100,
  className = '',
}: {
  value?: number;
  max?: number;
  className?: string;
}) {
  const pct = max > 0 ? Math.min(100, Math.max(0, (value / max) * 100)) : 0;
  return (
    <div
      role="progressbar"
      aria-valuemin={0}
      aria-valuemax={max}
      aria-valuenow={value}
      className={`h-1.5 overflow-hidden rounded-full bg-[color-mix(in_srgb,var(--atrain-fg)_12%,transparent)] ${className}`}
    >
      <div
        className="h-full rounded-full bg-[var(--atrain-ribbon)] transition-[width] duration-200"
        style={{ width: `${pct}%` }}
      />
    </div>
  );
}