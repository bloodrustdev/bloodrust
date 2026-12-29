# bloodrust.dev

Static source for https://bloodrust.dev. The Vercel project is bloodrust-site on team nbgn and is not connected to GitHub. Deploy this directory with the Vercel CLI or API, excluding this README.

index.html and mobile.html contain the same page. Each embeds the hero image appropriate to its device to avoid delaying the largest contentful paint. Vercel routes mobile user agents to mobile.html. Both pages remain responsive when resized and use external responsive images for other sizes and formats.

Run python3 generate.py from this directory after changing template.html or the embedded images to regenerate both pages.
