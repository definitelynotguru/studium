# Glossary

## Library

A durable ownership boundary for research items, collections, files and settings. A personal library is local-first; group libraries are a future sync concept.

## Item

A citable or organizable research object. Items have a stable identity, an item kind, typed metadata fields, ordered creators, tags and relationships. Attachments, notes and annotations can be represented as related objects rather than anonymous payloads.

## Metadata field

A named fact about an item, such as title, date, DOI, publication title or abstract. Field validity depends on the item kind, but unknown imported fields are preserved rather than silently discarded.

## Creator

A person or organization contributing to an item in a named role and ordered position. The same person can appear with different roles on different items.

## Collection

A user-arranged grouping of items. Collections form a tree. Membership is many-to-many; putting an item in one collection does not remove it from another.

## Tag

A user- or system-assigned label attached to an item. Tags are not hierarchical.

## Attachment

A file, link, snapshot or embedded object associated with an item. An attachment has a link mode, content type, stable path meaning and content hash when available.

## Note

Rich text written by the user. Notes can stand alone or attach to an item, attachment, annotation or workspace object.

## Annotation

A positioned mark or comment on a document, image, PDF page, EPUB location or snapshot. Its coordinates belong to the annotated content and must survive zooming, rendering-scale changes and page rotation.

## Relationship

A directed, provenance-bearing connection between research objects. Relationships have a kind, confidence, evidence and source. They are data, not merely a visualization.

## Knowledge graph

The queryable projection of relationships among items, creators, topics, notes, external works and workspace objects.

## Provenance

The record of where a fact or relationship came from: user action, imported metadata, PDF extraction, external enrichment or inference.

## Workspace

A research project view over a library. It contains research questions, hypotheses, reading queues, evidence links, notes and progress state without duplicating the underlying items.

## Research question

A question the workspace is trying to answer. It can link to evidence, notes, reading queue entries and hypotheses, and it carries explicit priority plus open/closed state.

## Hypothesis

A falsifiable statement tracked by a workspace, with linked supporting and contradicting evidence.

## Reading queue

An ordered set of items, priorities and reading states inside a workspace.

## Reader scroll mode

How a document reader moves through pages: continuously as a vertical flow, or one page at a time. The mode is part of reading position because returning to a document should preserve how it was being read.

## Ink annotation

A freehand PDF drawing stored as one or more PDF-coordinate paths with a stroke width. Ink geometry belongs to the document content, so it must scale, rotate and persist independently of screen pixels.

## Intrinsic page rotation

A clockwise quarter-turn stored in a PDF page itself. Rotating a page changes the document content for every future viewer; it is not a temporary zoom or viewing preference.

## Evidence

A relationship between a research assertion and the item, note, annotation or external record that supports or contradicts it.

## Evidence card

A workspace-visible piece of evidence containing an exact excerpt or summary, a researcher comment, its source object and its effect on a hypothesis.

## Evidence board

The ordered collection of evidence cards in a workspace. It is a project view over library evidence, not a copy of the underlying research objects.

## Evidence polarity

Whether evidence supports, contradicts or is neutral toward a hypothesis.

## Research gap candidate

A relevant external or collected work ranked for attention because it is absent from the library or has not yet been read. Ranking considers citation impact, relationship direction, topical overlap and library availability.

## Parity scenario

An executable comparison against the reference behavior or appearance. It includes initial data, actions, expected visible state and expected persistent effects.

## Capability flag

An explicit switch enabling an incomplete subsystem during development. Capability flags prevent partial implementations from silently becoming trusted behavior.

## Image annotation

A rectangular PDF page region marked for capture and reuse. Its geometry belongs to the document content and must persist, scale and rotate in PDF coordinates independently of the rendered bitmap.
