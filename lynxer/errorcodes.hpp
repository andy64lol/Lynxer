#pragma once

// Stable numeric diagnostic codes (LE001 ...). The named codes from
// error.hpp remain the primary category names; these numbers give every
// diagnostic a short, greppable identifier, e.g. LE001 setupFunctionMissing.
// Generated from lynxer/errorcodes.txt by scripts/check-error-codes.sh.

#include <string>

namespace lynxer {

inline const char* leCodeFor(const std::string& name) {
    if (name == "binaryOperatorUnsupported") return "LE001";
    if (name == "charEscapeCharacterUnknown") return "LE002";
    if (name == "charEscapeUnterminated") return "LE003";
    if (name == "charLengthInvalid") return "LE004";
    if (name == "charUnterminated") return "LE005";
    if (name == "characterUnexpected") return "LE006";
    if (name == "classUnknown") return "LE007";
    if (name == "commentMultilineUnterminated") return "LE008";
    if (name == "deprecatedClassDeclaration") return "LE009";
    if (name == "deprecatedFunctionDeclaration") return "LE010";
    if (name == "deprecatedGlobalPrefix") return "LE011";
    if (name == "deprecatedOperator") return "LE012";
    if (name == "deprecatedTupleCoercion") return "LE013";
    if (name == "deprecatedWinApiBuiltin") return "LE014";
    if (name == "divisionByZero") return "LE015";
    if (name == "fieldAccessOnNone") return "LE016";
    if (name == "fieldUnknown") return "LE017";
    if (name == "foreverMissingBreak") return "LE018";
    if (name == "functionDuplicated") return "LE019";
    if (name == "functionUnknown") return "LE020";
    if (name == "integerLiteralOutOfRange") return "LE021";
    if (name == "iterateCountInvalid") return "LE022";
    if (name == "lintConversionMayLoseInformation") return "LE023";
    if (name == "lintTypeMismatch") return "LE024";
    if (name == "lintUnreachableStatement") return "LE025";
    if (name == "lintUnusedParameter") return "LE026";
    if (name == "lintUnusedVariable") return "LE027";
    if (name == "macroBodyExpected") return "LE028";
    if (name == "macroCodeblockUnterminated") return "LE029";
    if (name == "macroDeclarationExpected") return "LE030";
    if (name == "macroDuplicated") return "LE031";
    if (name == "macroExpansionLimitExceeded") return "LE032";
    if (name == "macroImportDuplicated") return "LE033";
    if (name == "macroInvocationUnterminated") return "LE034";
    if (name == "macroUnknown") return "LE035";
    if (name == "mainFunctionMissing") return "LE036";
    if (name == "methodUnknown") return "LE037";
    if (name == "moduleNameMissing") return "LE038";
    if (name == "moduleNotFound") return "LE039";
    if (name == "nameDuplicated") return "LE040";
    if (name == "nameUnknown") return "LE041";
    if (name == "nativeModuleLifecycleFailure") return "LE042";
    if (name == "nativeModuleLoadFailed") return "LE043";
    if (name == "nativeValueInvalid") return "LE044";
    if (name == "nativeValueNestingExceeded") return "LE045";
    if (name == "nativeValueResultNull") return "LE046";
    if (name == "nativeValueTooManyItems") return "LE047";
    if (name == "nativeValueTypeTagUnknown") return "LE048";
    if (name == "nativeValueTypeUnsupported") return "LE049";
    if (name == "numericValueExpected") return "LE050";
    if (name == "parameterExpected") return "LE051";
    if (name == "parserExpected") return "LE052";
    if (name == "rangeStepZero") return "LE053";
    if (name == "rangeTypeInvalid") return "LE054";
    if (name == "runtimeError") return "LE055";
    if (name == "setupFunctionMissing") return "LE056";
    if (name == "stringEscapeCharacterUnknown") return "LE057";
    if (name == "stringEscapeUnterminated") return "LE058";
    if (name == "stringUnterminated") return "LE059";
    if (name == "structHasNoField") return "LE060";
    if (name == "typeDuplicated") return "LE061";
    if (name == "typeUnknown") return "LE062";
    if (name == "unaryNumberRequired") return "LE063";
    if (name == "unaryOperatorUnsupported") return "LE064";
    if (name == "valueNotCallable") return "LE065";
    if (name == "valueTypeMismatch") return "LE066";
    if (name == "variableUnknown") return "LE067";
    return "LE000";
}

inline std::string displayCode(const std::string& name) {
    return std::string(leCodeFor(name)) + " " + name;
}

} // namespace lynxer
