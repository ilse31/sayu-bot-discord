import { withAuth } from "next-auth/middleware";
import { NextResponse } from "next/server";

const isAdminApi = (pathname: string) => pathname.startsWith("/api/admin");

export default withAuth(
    function middleware(req) {
        // API callers get a 401 instead of a redirect to the sign-in page.
        if (isAdminApi(req.nextUrl.pathname) && !req.nextauth.token) {
            return NextResponse.json({ error: "Unauthorized" }, { status: 401 });
        }
        return NextResponse.next();
    },
    {
        callbacks: {
            // API requests without a token are rejected in the function above.
            authorized: ({ req, token }) => !!token || isAdminApi(req.nextUrl.pathname),
        },
        pages: {
            signIn: "/api/auth/signin", // Redirect here if not authorized
        },
    }
);

// First layer only: API routes must still check the session themselves.
export const config = { matcher: ["/admin/:path*", "/api/admin/:path*"] };
