# Captures of a delivery

How the screenshots of a pull request reach its reviewers on the provider and in Alondra.

## What the check may reach
<!-- section: delivery-captures.boundary-overview explains: delivery-captures.boundary -->

The check reads the pull request's description once, when the final delivery arrives, and compares it with the delivery's attachments. It depends on no other component with specs.

## Every capture the pull request shows is attached
<!-- section: delivery-captures.gate-overview explains: delivery-captures.gate, decision:pr-captures-are-uploads -->

A capture is uploaded to the pull request as an attachment and the same file goes with the final delivery. Alondra reads the description once: each uploaded image must name its file in its alt text and the delivery must attach a file of that name, a PNG or JPEG of at most 10 MB, and there are at most 100. The attached file may still be in the task's worktree: Alondra copies it when it stores the card. One it cannot read is refused with why: it no longer exists, it is outside Alondra's files folder and the task's worktrees, or there is no permission to open it. An image that is a file of the repository is refused, by relative path, by branch or by commit, unless it is the evidence of a spec. Images from elsewhere, such as badges, are not captures. When the provider cannot be reached the delivery is refused and the node delivers again. A refused delivery creates no card and lists every problem with what to do.

## How the node shows captures
<!-- section: delivery-captures.skill-overview explains: delivery-captures.skill -->

The node keeps captures in a folder git ignores, uploads them with `gh pr create` or `gh pr edit` and `--attach` (or the provider's own upload), writes each file's name as the alt text, attaches the same files to its final result, and checks the provider's rendered description: each capture is an upload that loads as an image. Where the provider has no attachments, the description lists the names and says they are seen in Alondra.

## Captures in the delivery card
<!-- section: delivery-card.captures-overview explains: delivery-card.captures -->

The delivery card shows the delivery's captures from the copies Alondra keeps, in the TUI, on the iPhone and on the Mac, each with its file name. It asks the provider for nothing, so they show while the provider is down or limits requests, after the branch is deleted and after a restart. Deliveries recorded earlier show what they recorded.
