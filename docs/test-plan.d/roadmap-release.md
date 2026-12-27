order: 350
risk: A release leaves out a merged feature, ticks a line whose issue is open (an open issue on a ticked line must be written `(part of [#N](link))`), leaves a line that says "in review" or "next build", or misses the "since" text
test: `roadmap-release.sh` before publishing
where: the tag workflow
state: planned (script written, not yet called)
