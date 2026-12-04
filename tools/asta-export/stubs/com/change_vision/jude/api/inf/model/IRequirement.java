// Compile stub for CI: only the part of Astah's API that AstaExport.java uses, declared
// as the API declares it (see tools/asta-export/README.md).
package com.change_vision.jude.api.inf.model;

public interface IRequirement extends com.change_vision.jude.api.inf.model.IClass {
    public abstract void setRequirementID(java.lang.String p0) throws com.change_vision.jude.api.inf.exception.InvalidEditingException;
    public abstract void setRequirementText(java.lang.String p0) throws com.change_vision.jude.api.inf.exception.InvalidEditingException;
}
