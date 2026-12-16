import { createFileRoute } from '@tanstack/react-router';
import { HomeLayout } from '~/chrome';

/** Catch-all: unknown URLs under the site base render a soft 404 (GitHub
 *  Pages normally intercepts unknown paths with its own 404.html first). */
export const Route = createFileRoute('/$')({
  component: SoftNotFound,
});

function SoftNotFound() {
  return (
    <HomeLayout>
      <section className="section">
        <div className="container">
          <h1>Page not found</h1>
          <p className="atrain-muted">
            The page you are looking for does not exist.{' '}
            <a href="./">Back to the home page</a>.
          </p>
        </div>
      </section>
    </HomeLayout>
  );
}