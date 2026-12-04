// Compile stub for CI: only the part of Astah's API that AstaExport.java uses, declared
// as the API declares it (see tools/asta-export/README.md).
package com.change_vision.jude.api.inf.editor;

public interface MindmapEditor extends com.change_vision.jude.api.inf.editor.DiagramEditor {
    public abstract com.change_vision.jude.api.inf.model.IMindMapDiagram createMindmapDiagram(com.change_vision.jude.api.inf.model.INamedElement p0, java.lang.String p1) throws com.change_vision.jude.api.inf.exception.InvalidEditingException;
    public abstract com.change_vision.jude.api.inf.presentation.INodePresentation createTopic(com.change_vision.jude.api.inf.presentation.INodePresentation p0, java.lang.String p1) throws com.change_vision.jude.api.inf.exception.InvalidEditingException;
    public abstract com.change_vision.jude.api.inf.presentation.INodePresentation createTopic(com.change_vision.jude.api.inf.presentation.INodePresentation p0, java.lang.String p1, java.lang.String p2) throws com.change_vision.jude.api.inf.exception.InvalidEditingException;
    public abstract com.change_vision.jude.api.inf.presentation.INodePresentation createFloatingTopic(java.lang.String p0, java.awt.geom.Point2D p1) throws com.change_vision.jude.api.inf.exception.InvalidEditingException;
    public abstract com.change_vision.jude.api.inf.presentation.ILinkPresentation createMMLinkPresentation(com.change_vision.jude.api.inf.presentation.INodePresentation p0, com.change_vision.jude.api.inf.presentation.INodePresentation p1) throws com.change_vision.jude.api.inf.exception.InvalidEditingException;
    public abstract void setBoundaryVisibility(com.change_vision.jude.api.inf.presentation.INodePresentation p0, boolean p1) throws com.change_vision.jude.api.inf.exception.InvalidEditingException;
}
